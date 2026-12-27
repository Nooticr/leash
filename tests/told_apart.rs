//! What a test of a program once told wrongly: a failure read as an answer,
//! a run that ended badly with no line saying so, a wait that never came.

use leash::Program;

/// What the tests of a program say is wrong, by name.
fn told(src: &str) -> Vec<(String, String)> {
    (Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n"))))
        .test()
        .into_iter()
        .map(|r| (r.name, r.failures.join("\n")))
        .collect()
}

fn plays(src: &str) {
    for (name, failures) in told(src) {
        assert_eq!(failures, "", "test \"{name}\"");
    }
}

/// The failure of the one test of a program.
fn fails(src: &str) -> String {
    let all = told(src);
    assert_eq!(all.len(), 1);
    assert_ne!(all[0].1, "", "the test passes, and should not");
    all[0].1.clone()
}

const BOOKS: &str = r#"
use roles { owner }
type Book { title: Text }
type Fault { why: Text }
api books {
  url: "https://books.example"
  tool find(id: Text) -> Book? get "/{id}" "Finds a book."
  tool lend(id: Text) -> Text post "/{id}" fails 422 as ok acts "Lends a book."
}
"#;

#[test]
fn an_address_that_holds_nothing_is_none_in_a_test_as_in_a_run() {
    plays(&format!(
        r#"{BOOKS}
main() {{
  call find(id: "x") -> book: Book?
  return if book.exists {{ "there" }} else {{ "none" }}
}}
test "not there" {{
  tool find fails "404 no such book"
  run main()
  expect result == "none"
}}
test "broken" {{
  tool find fails "500 it fell over"
  run main()
  expect failed
}}
"#
    ));
}

#[test]
fn a_run_that_failed_with_no_line_saying_so_fails_its_test() {
    let why = fails(&format!(
        r#"{BOOKS}
main() {{
  call find(id: "x") -> book: Book?
  return "there"
}}
test "looks well" {{
  tool find fails "500 it fell over"
  run main()
  expect called find
}}
"#
    ));
    assert!(why.contains("500 it fell over"), "{why}");
}

#[test]
fn a_retry_with_no_end_comes_to_one_in_a_test() {
    let why = fails(&format!(
        r#"{BOOKS}
main() {{
  call lend(id: "x") -> how: Text {{ on fail {{ retry unlimited backoff 1s up to 5m  notify owner "x" then abort }} }}
  return how
}}
test "never ends" {{
  tool lend fails "500 down"
  run main()
  expect result == "x"
}}
"#
    ));
    assert!(why.len() < 2000, "{why}");
}

#[test]
fn a_status_that_is_an_answer_is_read_with_its_body() {
    plays(
        r#"
use roles { owner }
type Fault { why: Text }
enum Lent { Yes(id: Text)  No(why: Text) }
api books {
  url: "https://books.example"
  tool lend(id: Text) -> Json post "/{id}" fails 422 as ok acts "Lends a book."
}
main() {
  call lend(id: "x") -> how: Json
  return how.at("why")?.text ?? "lent"
}
test "refused, with a reason that holds a colon" {
  tool lend fails "422 {\"why\": \"on loan: until May\"}"
  run main()
  expect result == "on loan: until May"
}
"#,
    );
}

#[test]
fn a_note_that_is_a_map_is_read_in_a_test() {
    plays(
        r#"
use roles { owner }
workflow count(names: List<Text>) -> Text {
  notes { seen: Map<Text, Int> = {} }
  access { run: [owner] }
  for n in names { note seen = seen.with(n, 1) }
  return "ok"
}
test "two names" {
  run count(names: ["a", "b", "a"]) as owner
  expect seen.len == 2
  expect !seen.is_empty
  expect seen.keys == ["a", "b"]
}
"#,
    );
}

#[test]
fn later_goes_by_the_waits_of_a_retry() {
    plays(&format!(
        r#"{BOOKS}
main() {{
  call lend(id: "x") -> how: Text? {{ on fail {{ retry 2 wait 3h  notify owner "gave up" then skip }} }}
  return how ?? "nobody"
}}
test "six hours of trying" {{
  tool lend fails "500 down"
  run main()
  later 7h
  expect notified owner
  expect result == "nobody"
}}
"#
    ));
}

#[test]
fn what_stands_in_the_system_prompt_was_told() {
    let why = fails(
        r#"
use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5"  system: "Never name the Blue Door."  on fail { notify owner "x" then abort } }
main() {
  task say_it -> words: Text { by: a  goal: "Greet."  ensure words != "" }
  return words
}
test "kept from it" {
  task say_it returns "Hello"
  run main()
  expect !told say_it "Blue Door"
}
"#,
    );
    assert!(why.contains("Blue Door"), "{why}");
}

#[test]
fn a_run_that_was_not_let_in_is_said_where_a_value_is_missing() {
    let src = |asks: &str, line: &str| {
        format!(
            r#"
use roles {{ owner, clerk }}
workflow count(n: Int) -> Text {{
  notes {{ seen: Int = 0 }}
  access {{ run: [owner] }}
  note seen += n
  return "ok"
}}
test "counts" {{
  run count(n: 2){asks}
  {line}
}}
"#
        )
    };
    plays(&src(" as owner", "expect seen == 2"));
    let why = fails(&src("", "expect seen == 2"));
    assert!(why.contains("the run is refused"), "{why}");
    assert!(why.contains("`run count(...) as owner`"), "{why}");
    let why = Program::parse(&src(" as owner", "expect !notified\n  expect seen == 2"));
    let why = why.err().unwrap().join("\n");
    assert!(why.contains("`expect !notified owner`"), "{why}");
}
