//! What the eighth outside readers stumbled over: forms the language did not
//! take, and messages that led nowhere.
use leash::Program;

fn parsed(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn refused(src: &str) -> String {
    match Program::parse(src) {
        Ok(_) => panic!("this was let through:\n{src}"),
        Err(e) => e.join("\n"),
    }
}

/// Every test of the program passes.
fn holds(src: &str) {
    let p = parsed(src);
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

const SHOP: &str = r#"use roles { owner }
api shop { url: "https://shop.example"
  tool find(q: Text) -> Text get "/items" "Finds."
}
"#;

#[test]
fn a_loop_plays_up_to_a_thousand_items_at_once() {
    holds(
        r#"use roles { owner }
main(wide: Int = 1000) -> Int {
  let all = for n in range(1, 4) parallel wide { yield n }
  return all.sum
}
test "a thousand" { run main() as owner  expect result == 10 }
test "one more" { run main(wide: 1001) as owner  expect failed "it is a count of items, from 1 to 1000, not 1001" }
"#,
    );
    let src = "main() -> Int { let all = for n in range(1, 4) parallel 5000 { yield n }  return all.sum }";
    let why = Program::parse(src).err().unwrap_or_default().join("\n");
    assert!(why.contains("up to 1000 of its items at once"), "{why}");
}

#[test]
fn the_most_rounds_of_a_loop_may_be_worked_out() {
    holds(
        r#"use roles { owner }
main(rounds: Int = 3) -> Text {
  n = repeat up to rounds until round == 2 { yield round }
  m = repeat up to rounds * 2 until round == 4 { yield round }
  return "{n} {m}"
}
test "as many as it takes" { run main(rounds: 2) as owner  expect result == "2 4" }
test "one too few" { run main(rounds: 1) as owner  expect failed "after 1 round(s), still not: round == 2" }
test "none" { run main(rounds: 0) as owner  expect failed "it is a count of rounds, 1 or more, not 0" }
test "a caller's number is no way around the ceiling" {
  run main(rounds: 5000000) as owner
  expect failed "more than the 1000000 a loop may take here"
}
"#,
    );
    let e = refused(
        "main(a: Text) -> Text {\n  repeat up to a until round == 2 { say \"x\" }\n  return a\n}\n",
    );
    assert!(e.contains("how many rounds `up to` allows"), "{e}");
    let e = refused(
        "main() -> Text {\n  repeat up to until round == 2 { say \"x\" }\n  return \"\"\n}\n",
    );
    assert!(e.contains("the most rounds the loop takes"), "{e}");
}

#[test]
fn a_call_may_be_tried_until_it_works() {
    holds(&format!(
        r#"{SHOP}main() -> Text {{
  call find(q: "x") -> r: Text {{ on fail transient {{ retry unlimited backoff 2s up to 5m }} }}
  return r
}}
test "it comes back" {{
  tool find fails "503 busy" then fails "503 busy" then fails "503 busy" then fails "503 busy" then returns "found"
  run main() as owner
  later 1h
  expect result == "found"
}}
"#
    ));
    let e = refused(&format!(
        "{SHOP}main() -> Text {{\n  call find(q: \"x\") -> r: Text {{ on fail transient {{ retry unlimited }} }}\n  return r\n}}\n"
    ));
    assert!(
        e.contains("says how long it waits between two tries"),
        "{e}"
    );
    let e = refused(&format!(
        "{SHOP}main() -> Text {{\n  call find(q: \"x\") -> r: Text {{ on fail transient {{ retry 4000000000 backoff 1s }} }}\n  return r\n}}\n"
    ));
    assert!(e.contains("retry unlimited"), "{e}");
}

/// Held back before its next try, a call has not failed: where the run stands
/// says so, and when it goes on.
#[test]
fn a_call_held_back_is_not_said_to_have_failed() {
    use leash::runtime::Outcome;
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let p = parsed(&format!(
        r#"use roles {{ owner }}
api shop {{ url: "http://127.0.0.1:{port}"
  tool find(q: Text) -> Text get "/items" "Finds."
}}
main(q: Text = "a") -> Text {{
  call find(q: q) -> found: Text {{ on fail transient, unavailable {{ retry unlimited backoff 1h }} }}
  return found
}}
"#
    ));
    let dir = std::env::temp_dir().join(format!("leash-small-words-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join("run.jsonl");
    let journal = journal.to_str().unwrap();
    let none = serde_json::json!({});
    let end = leash::Engine::new(&p, leash::live::LiveHost::new(&p.file))
        .journal(journal)
        .run(None, &none, &none, "")
        .unwrap();
    assert!(matches!(end.outcome, Outcome::Waiting), "{:?}", end.outcome);
    let s = leash::status(journal).unwrap();
    let step = &s["steps"][1];
    assert_eq!(step["state"], "retrying", "{step:#}");
    assert_eq!(step["failure"]["kind"], "unavailable", "{step:#}");
    assert_eq!(step["next_try"]["attempt"], 2, "{step:#}");
    assert_eq!(step["next_try"]["at"], s["wakes_at"], "{s:#}");
    assert!(step["ended_at"].is_null(), "{step:#}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_loop_that_ends_on_an_answer_hands_one_out() {
    let with = |body: &str| {
        format!(
            r#"{SHOP}main() -> Text {{
  found = repeat until answer != none {{
    call find(q: "x") -> answer: Text? {{ on fail {{ skip }} }}
    {body}
  }}
  return found
}}
"#
        )
    };
    parsed(&with("yield answer"));
    // A program written before that was known asks whether it is none.
    for old in [
        "found ?? \"never\"",
        "if found == none { \"never\" } else { found }",
        "match found { none => \"never\", f => f }",
    ] {
        parsed(&with("yield answer").replace("return found", &format!("return {old}")));
    }
    // Left early, or handed something else: it may be none as before.
    for body in [
        "if round == 3 { break }\n    yield answer",
        "let other: Text? = none\n    yield other",
        "if round == 3 { yield answer }",
    ] {
        let e = refused(&with(body));
        let whole = e.contains("may be none") || e.contains("nothing to hand out");
        assert!(whole, "{body}: {e}");
    }
}

#[test]
fn a_message_names_the_word_that_was_meant() {
    let e = refused("main() -> Text {\n  let x = \"a\" + env(\"HOME\")\n  return x\n}\n");
    assert!(e.contains("`let bucket = env(\"CLAIMS_BUCKET\")`"), "{e}");
    let agent = "use roles { owner }\nagent a { provider: openai  model: \"m\"  key: K }\n";
    let e = refused(&format!(
        "{agent}main() -> Text {{\n  agent: a\n  on fail {{ notify owner \"it broke: {{error}}\"  abort }}\n  task t -> r: Text {{ prompt: \"x\"  ensure r.exists }}\n  return r\n}}\n"
    ));
    assert!(e.contains("why it failed is `failure_reason`"), "{e}");
    let e = refused(&format!(
        "{agent}main() -> Text {{\n  agent: a\n  on fail {{ notify owner \"no\"  abort }}\n  task reply -> answer: Text {{ prompt: \"x\"  ensure reply.words <= 9 }}\n  return answer\n}}\n"
    ));
    assert!(e.contains("what it hands in is `answer`"), "{e}");
}
