//! Times and counts that a program works out: until when an item or a signal
//! is for anybody, when one is due, and how many items a loop takes.

use leash::Program;

fn passes(src: &str) {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    for t in p.test() {
        assert!(
            t.failures.is_empty(),
            "{}: {}",
            t.name,
            t.failures.join("\n")
        );
    }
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

const DESK: &str = r#"
use roles { owner }
type Job { id: Text }
queue jobs: Job by id
queue refused: Job by id
signal hurry: Text
"#;

#[test]
fn an_item_and_a_signal_are_for_anybody_as_long_as_the_program_works_out() {
    passes(&format!(
        r#"{DESK}
workflow heard(what: Text) -> Text {{ on signal hurry as owner  return what }}
main(m: Int = 5, most: Int = 2) -> Text {{
  add jobs Job {{ id: "a" }} expires in m * 1m due in 2 * 1h
  add jobs Job {{ id: "b" }} expires in 30m
  add jobs Job {{ id: "c" }}
  add refused Job {{ id: "z" }}
  emit hurry("x") {{ expires: m * 1m }}
  got = for x in jobs.ready limit most where x.id != "z" {{ yield x.id  close jobs x done }}
  wait 6m
  let s = jobs.status("a")
  return "{{got.join(" ")}}: {{s.state}}"
}}
test "worked out" {{
  run main() as owner
  later 6m
  expect result == "a b: done"
  expect refused.len == 1
}}
test "one of them" {{ run main(most: 0 + 1) as owner  later 6m  expect result == "a: done" }}
test "none, and the time of the first is over" {{ run main(most: 0) as owner  later 6m  expect result == ": blocked" }}
test "longer than it takes" {{ run main(m: 7, most: 0) as owner  later 6m  expect result == ": ready" }}
test "less than none" {{ run main(most: -1) as owner  later 6m  expect failed "0 or more, not -1" }}
test "a time that is over as it is said" {{ run main(m: 0) as owner  later 6m  expect result == "b c: blocked" }}
"#
    ));
}

#[test]
fn what_is_worked_out_is_a_number() {
    let with = |step: &str| {
        format!("{DESK}main(t: Text = \"5\") -> Text {{\n  {step}\n  return \"x\"\n}}\n")
    };
    let job = "Job { id: \"a\" }";
    refused(
        &with(&format!("add jobs {job} expires in t * 1m")),
        "Number",
    );
    refused(&with("emit hurry(\"x\") { expires: t * 1m }"), "Number");
    refused(
        &with("for x in jobs.ready limit t { close jobs x done }"),
        "Int",
    );
    refused(
        &with("for x in jobs.ready limit gone { close jobs x done }"),
        "gone",
    );
    refused(
        &with(&format!("add jobs {job} expires in t")),
        "`expires in` takes a duration, or a number times one",
    );
}
