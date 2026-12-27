//! What a person says to a question, and what becomes of it: each call of a
//! turn on its own yes, a no for good that the agent hears, the words and the
//! person of an `always`, a question one may leave unanswered, and an answer
//! that cannot be one.

use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn plays(src: &str) {
    let reports = accepted(src).test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert_eq!(r.failures.join("\n"), "", "test \"{}\"", r.name);
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("leash-answers-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn events(journal: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(journal).unwrap_or_default();
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const SHOP: &str = r#"use roles { app, reviewer }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: K }
api shop {
  url: "https://shop.example"
  tool cancel(order: Int) -> Text once post "/orders/{order}/cancel" "Cancel an order."
  tool mail(subject: Text) -> Text once post "/mails" "Send a mail."
}
"#;

/// Two calls of one turn wait for two answers: each goes out on its own.
#[test]
fn a_call_goes_out_on_its_own_yes() {
    plays(&format!(
        r#"{SHOP}policy {{ approve tool_call shop.* by reviewer, refused skip }}
main() -> Text {{
  agent: a
  task work -> r: Text {{ goal: "x"  tools: [cancel, mail]  ensure r == "done" }}
  return r
}}
test "the first alone" {{
  run main() as app
  task work calls cancel(order: 2) calls mail(subject: "hi") returns "done"
  answer work when order == 2 with approve
  tool cancel returns "ok"
  expect waiting
  expect called cancel 1 times
}}
test "the second alone" {{
  run main() as app
  task work calls cancel(order: 2) calls mail(subject: "hi") returns "done"
  answer work when subject == "hi" with approve
  tool mail returns "ok"
  expect waiting
  expect called mail 1 times
}}
test "one after the other, each sent once" {{
  run main() as app
  task work calls cancel(order: 2) calls mail(subject: "hi") returns "done"
  answer work when subject == "hi" with approve
  answer work when order == 2 with reject "not that one"
  tool mail returns "ok"
  expect result == "done"
  expect called mail 1 times
}}"#
    ));
}

const CANCELS: &str = r#"policy {
  rule cancels for shop.cancel {
    ask reviewer otherwise, refused skip "The cancellation was not made."
    reviewer may change it up to auto
  }
}
main() -> Text {
  agent: a
  access { run: [app]  decide: [reviewer] }
  task work -> r: Text { goal: "x"  tools: [cancel]  ensure r == "none" }
  return r
}
"#;

/// `reject always`: the calls it then refuses are told to the agent as the no
/// it was, where the policy says `refused skip`; a `never` of the program is
/// not a person's word, and fails the task as ever.
#[test]
fn a_no_for_good_is_told_to_the_agent() {
    plays(&format!(
        r#"{SHOP}{CANCELS}test "for this run" {{
  run main() as app
  task work calls cancel(order: 1) then calls cancel(order: 2) returns "none"
  answer work with reject always this run
  expect result == "none"
}}
test "from now on" {{
  run main() as app
  task work calls cancel(order: 1) then calls cancel(order: 2) returns "none"
  answer work with reject always
  expect result == "none"
}}"#
    ));
    let never = CANCELS
        .replace(
            "ask reviewer otherwise",
            "never when order == 2\n    ask reviewer otherwise",
        )
        .replace("up to auto", "up to auto when order != 2");
    plays(&format!(
        r#"{SHOP}{never}test "the program's own never" {{
  run main() as app
  task work calls cancel(order: 2) returns "none"
  expect failed
}}"#
    ));
}

/// The words and the person of an `always` are on record, kept with the
/// setting, and what the agent is told of the next call.
#[test]
fn an_always_keeps_its_reason_and_its_person() {
    use leash::host::{open_spec, Host, ToolCall, ToolSpec, Turn, TurnRequest};
    struct Cancels(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
    impl Host for Cancels {
        fn turn(&mut self, r: &TurnRequest) -> Result<Turn, String> {
            let said: Vec<String> = r
                .messages
                .iter()
                .filter_map(|m| match m {
                    leash::host::Msg::ToolResults(v) => {
                        Some(v.iter().map(|x| x.content.clone()).collect::<Vec<_>>())
                    }
                    _ => None,
                })
                .flatten()
                .collect();
            let n = said.len();
            *self.0.lock().unwrap() = said;
            let call = |name: &str, args: Value| Turn {
                calls: vec![ToolCall {
                    id: format!("c{n}"),
                    name: name.into(),
                    args,
                }],
                ..Default::default()
            };
            Ok(match n {
                0 | 1 => call("cancel", json!({"order": n + 1})),
                _ => call("submit", json!({"r": "none"})),
            })
        }
        fn tool_spec(&mut self, name: &str) -> ToolSpec {
            open_spec(name)
        }
        fn tool(&mut self, name: &str, _: &Value) -> Result<Value, String> {
            panic!("`{name}` was called");
        }
        fn judge(
            &mut self,
            _: &leash::ast::AgentDecl,
            _: &str,
            _: &str,
            _: &Value,
        ) -> Option<bool> {
            None
        }
        fn handler(&mut self, _: &leash::Call) -> Result<(), String> {
            Ok(())
        }
    }
    let dir = scratch("reason");
    let program = accepted(&format!("{SHOP}{CANCELS}"));
    let journal = dir.join("r.jsonl").display().to_string();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let board = || leash::board::FileBoard(dir.join("board.json"));
    let play = || {
        let engine = Engine::new(&program, Cancels(heard.clone()))
            .journal(&journal)
            .board(board());
        engine
            .run(None, &json!({}), &json!({}), "app")
            .unwrap()
            .outcome
    };
    assert!(matches!(play(), Outcome::Waiting));
    let ask = leash::pending(&journal).unwrap()[0]["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let no = |answer: &str, why| {
        leash::autonomy::answer_always_as(
            &program.file,
            &board(),
            &journal,
            &ask,
            answer,
            None,
            "reviewer",
            false,
            Some("dana"),
            why,
        )
    };
    assert!(no("approve", Some("x")).unwrap_err().contains("reject"));
    no("reject", Some("orders are frozen")).unwrap();
    let out = play();
    assert!(matches!(&out, Outcome::Done(v) if v == "none"), "{out:?}");
    let answered = events(&journal)
        .into_iter()
        .find(|e| e["kind"] == "ask.answered")
        .unwrap();
    assert_eq!(answered["data"]["who"], "dana");
    assert_eq!(answered["data"]["value"]["reason"], "orders are frozen");
    let told = heard.lock().unwrap().clone();
    for said in &told {
        assert!(said.contains("orders are frozen"), "{told:?}");
        assert!(said.contains("The cancellation was not made."), "{told:?}");
    }
    let shown = leash::autonomy::show(&program.file, &board()).to_string();
    assert!(shown.contains("orders are frozen"), "{shown}");
}

/// `-> a: Text?`: whoever is asked may leave it, and the run goes on with
/// nothing; a question that must have its answer ends the run, as before.
#[test]
fn an_optional_question_may_be_declined() {
    plays(
        r#"use roles { client }
type Size = "small" | "large"
workflow colour() -> Text {
  ask client -> c: Text? { label: "What colour?" }
  ask client -> s: Size? { label: "What size?" }
  return "{c ?? "any"} {s?.to_text ?? "any"}"
}
workflow must() -> Text {
  ask client -> c: Text { label: "What colour?" }
  return c
}
test "neither" {
  run colour() as client
  answer c with reject
  answer s with reject
  expect result == "any any"
}
test "one of them" {
  run colour() as client
  answer c with provide "red"
  answer s with reject
  expect result == "red any"
}
test "it must be said" {
  run must() as client
  answer c with reject
  expect failed
}"#,
    );
}

const ASKS: &str = r#"use roles { owner }
type Pick = "red" | "blue"
main() -> Text {
  access { run: [owner]  decide: [owner] }
  ask owner -> who: Text { label: "Who?" }
  ask owner -> pick: Pick { label: "Which?" }
  ask owner -> n: Int { label: "How many?" }
  return "{who} {pick} {n}"
}
"#;

fn leash(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8_lossy(&said).into())
}

/// An answer that cannot be one is refused to the person who gives it, and
/// the question stays as it was; a text needs no quotes of JSON.
#[test]
fn a_wrong_answer_is_refused_to_whoever_gives_it() {
    let dir = scratch("wrong");
    std::fs::write(dir.join("main.leash"), ASKS).unwrap();
    let run = || leash(&dir, &["run", ".", "--as", "owner", "--journal", "r.jsonl"]);
    let answer = |value: &str| {
        let journal = dir.join("r.jsonl").display().to_string();
        let open = leash::pending(&journal).unwrap();
        let id = open[0]["data"]["id"].as_str().unwrap().to_string();
        let args = [
            "answer", "r.jsonl", &id, "provide", "--as", "owner", "--value", value,
        ];
        leash(&dir, &args)
    };
    run();
    // As text, whatever it looks like.
    let (ok, said) = answer("Alice Smith");
    assert!(ok, "{said}");
    run();
    let (ok, said) = answer("green");
    assert!(!ok && said.contains("not one of the answers"), "{said}");
    assert!(said.contains("red"), "{said}");
    let (ok, said) = answer("blue");
    assert!(ok, "{said}");
    run();
    let (ok, said) = answer("\"three\"");
    assert!(!ok && said.contains("wants Int"), "{said}");
    let (ok, said) = answer("3");
    assert!(ok, "{said}");
    let (ok, said) = run();
    assert!(ok && said.contains("Alice Smith blue 3"), "{said}");
    let refused = events(&dir.join("r.jsonl").display().to_string())
        .iter()
        .filter(|e| e["kind"] == "output.rejected")
        .count();
    assert_eq!(refused, 0);
}

/// A question says what its answer must be, beyond its type: one that is not
/// is asked for again, and whoever answers reads why.
#[test]
fn a_question_says_what_its_answer_must_be() {
    plays(
        r#"use roles { client }
main(stock: Int) -> Text {
  access { run: [client]  decide: [client] }
  ask client -> n: Int {
    label: "How many?"
    ensure n >= 1 && n <= stock else "Between 1 and {stock}, the stock we have"
  }
  ask client -> phone: Text? { label: "Your number?"  ensure phone.starts_with("+") else "With its country, +33..." }
  ask client -> why: Text { label: "What for?"  ensure why.trim != "" }
  return "{n} {phone ?? "none"} {why}"
}
test "asked again until it holds" {
  run main(stock: 5) as client
  answer n with provide 9
  answer n with provide 0
  answer n with provide 5
  answer phone with provide "0612"
  answer phone with provide "+33612"
  answer why with provide " "
  answer why with provide "tea"
  expect result == "5 +33612 tea"
}
test "a declined one is held to nothing" {
  run main(stock: 5) as client
  answer n with provide 1
  answer phone with reject
  answer why with provide ""
  expect waiting
  expect event output.rejected
}"#,
    );
    let refused = |line: &str, why: &str| {
        let src = format!(
            "use roles {{ owner }}\nmain() -> Text {{\n  ask owner -> n: {line}\n  return \"x\"\n}}"
        );
        match Program::parse(&src) {
            Ok(_) => panic!("accepted: {line}"),
            Err(e) => assert!(e.join("\n").contains(why), "{}", e.join("\n")),
        }
    };
    refused(r#"Int { ensure n }"#, "true or false");
    refused(r#"Int { ensure m > 1 }"#, "`m`");
    refused(r#"Approval { ensure n }"#, "a yes or a no");
    refused(r#"Text { ensure judge "it is polite" }"#, "no model judges");
    // The person sees the rule with the question, and why an answer was not
    // taken with the next.
    let dir = scratch("must");
    let src = "use roles { owner }\nmain(stock: Int = 5) -> Text {\n  access { run: [owner]  decide: [owner] }\n  ask owner -> n: Int { label: \"How many?\"  ensure n <= stock else \"At most {stock}\" }\n  return \"{n}\"\n}";
    std::fs::write(dir.join("main.leash"), src).unwrap();
    let journal = dir.join("r.jsonl").display().to_string();
    let asked = || leash::pending(&journal).unwrap()[0]["data"].clone();
    leash(&dir, &["run", ".", "--as", "owner", "--journal", "r.jsonl"]);
    assert_eq!(asked()["context"]["must"], json!(["At most 5"]));
    let id = asked()["id"].as_str().unwrap().to_string();
    let nine = [
        "answer", "r.jsonl", &id, "provide", "--as", "owner", "--value", "9",
    ];
    assert!(leash(&dir, &nine).0);
    leash(&dir, &["run", ".", "--as", "owner", "--journal", "r.jsonl"]);
    assert_eq!(asked()["context"]["not_taken"], "At most 5");
    assert_eq!(asked()["not_taken"], "At most 5");
}
