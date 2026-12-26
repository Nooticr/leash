//! What `leash check` lets through, a run can do. Every method of the
//! language is asked of every kind of value, in every form it could be
//! written: what the compiler accepts must not be refused by the run for
//! what it is (a wrong place, a wrong number of values, no such method).

use leash::{Engine, Outcome, Program};
use serde_json::json;

mod no_host {
    use leash::host::*;
    use serde_json::Value;
    pub struct Nobody;
    impl Host for Nobody {
        fn turn(&mut self, _: &TurnRequest) -> Result<Turn, String> {
            Err("no model here".into())
        }
        fn tool_spec(&mut self, full: &str) -> ToolSpec {
            open_spec(full)
        }
        fn tool(&mut self, full: &str, _: &Value) -> Result<Value, String> {
            Err(format!("no {full} here"))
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
        fn handler(&mut self, _: &Call) -> Result<(), String> {
            Ok(())
        }
    }
}

const VALUES: &[(&str, &str)] = &[
    ("Text", "\"b a\""),
    ("a date", "\"2027-03-08\""),
    ("Int", "5"),
    ("Number", "2.5"),
    ("a whole Number", "[5.0, 0.5].first ?? 0.5"),
    ("Bool", "true"),
    ("Money", "5.00 EUR"),
    ("List<Int>", "[3, 1, 2]"),
    ("List<Number>", "[3, 0.5]"),
    ("List<Text>", "[\"b\", \"a\"]"),
    ("List<Bool>", "[true, false]"),
    ("List<Money>", "[5.00 EUR, 1.00 EUR]"),
    (
        "List<P>",
        "[P { name: \"b\", size: 2 }, P { name: \"a\", size: 1 }]",
    ),
    ("List<List<Int>>", "[[1], [2, 3]]"),
    ("List<(Text, Int)>", "[(\"a\", 1), (\"b\", 2)]"),
    ("Map<Text, Int>", "Map { \"a\": 1, \"b\": 2 }"),
    ("Map<Text, Text>", "Map { \"a\": \"x\" }"),
    ("P", "P { name: \"b\", size: 2 }"),
    ("(Text, Int)", "(\"a\", 1)"),
];

const GIVEN: &[&str] = &[
    "",
    "()",
    "(1)",
    "(0.5)",
    "(0.5, 1)",
    "(0.5, \"EUR\")",
    "(\"a\")",
    "(1, 2)",
    "(\"a\", \"b\")",
    "(1, \"a\")",
    "(\"a\", 1)",
    "([1])",
    "([\"a\"])",
    "(true)",
    "(1.00 EUR)",
    "(Map { \"a\": 1 })",
    "(\"b\", x => x)",
    "(x => x)",
    "(x => true)",
    "(x => 1)",
    "(x => \"a\")",
    "((a, b) => true)",
    "((a, b) => a)",
    "((a, b) => b)",
    "(0, (a, x) => a)",
    "(x => [x])",
    "(x => (\"k\", x))",
];

/// What a run may say of a text that is not what a method asks of it.
const WORDS: &[&str] = &[
    "is not a date written",
    "is asked of a date written",
    "is asked of a moment written",
    "is not a time zone",
    "write it as a number with a point",
    "write its three letters",
];

/// Every method, in every form, of some kinds of value: how many the
/// compiler takes, and what the run says of those it does not play.
fn asked(values: &[(&str, &str)], names: &[String]) -> (usize, Vec<String>) {
    let (mut tried, mut wrong) = (0, vec![]);
    for (kind, value) in values {
        for name in names {
            for given in GIVEN {
                let src = format!(
                    "type P {{ name: Text, size: Int }}\nworkflow main() -> Text {{\n  let v = {value}\n  let r = v.{name}{given}\n  return \"{{r.to_json}}\"\n}}\n"
                );
                let Ok(p) = Program::parse(&src) else {
                    continue;
                };
                tried += 1;
                let end = Engine::new(&p, no_host::Nobody)
                    .without_sleeping()
                    .run(None, &json!({}), &json!({}), "")
                    .map(|r| r.outcome);
                match end {
                    Ok(Outcome::Done(_)) => {}
                    Ok(Outcome::Failed(why)) | Err(why) => {
                        wrong.push(format!("{kind}: v.{name}{given}: {why}"))
                    }
                    Ok(_) => wrong.push(format!("{kind}: v.{name}{given}: it did not end")),
                }
            }
        }
    }
    (tried, wrong)
}

#[test]
fn what_the_compiler_accepts_a_run_can_do() {
    let mut names: Vec<String> = leash::members::offered_names()
        .into_iter()
        .map(String::from)
        .collect();
    names.sort();
    names.dedup();
    assert!(names.len() > 100, "{}", names.len());
    // Side by side, a few kinds of value each.
    let shares: Vec<_> = VALUES.chunks(VALUES.len().div_ceil(4)).collect();
    let said: Vec<(usize, Vec<String>)> = std::thread::scope(|on| {
        let going: Vec<_> = shares
            .iter()
            .map(|share| on.spawn(|| asked(share, &names)))
            .collect();
        going.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let tried: usize = said.iter().map(|(n, _)| n).sum();
    let mut wrong: Vec<String> = said.into_iter().flat_map(|(_, w)| w).collect();
    assert!(tried > 500, "{tried}");
    // What the words of a text say (a date, a rate, a zone) is for the run.
    wrong.retain(|w| !WORDS.iter().any(|s| w.contains(s)));
    assert!(
        wrong.is_empty(),
        "of {tried} the compiler accepts, the run refuses {}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A service asks for one or the other: each is what every other tool makes
/// of the same bytes.
#[test]
fn a_text_has_the_hash_a_service_asks_for() {
    let src = r#"
main(t: Text = "Leash é") -> Text { return [t.md5, t.sha1, t.sha384, t.sha512, t.sha256.first_chars(8)].join(" ") }
test "each" {
  run main()
  expect "".md5 == "d41d8cd98f00b204e9800998ecf8427e"
  expect "abc".sha1 == "a9993e364706816aba3e25717850c26c9cd0d89d"
}
"#;
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let out = Engine::new(&p, no_host::Nobody).run(None, &json!({}), &json!({}), "owner");
    // As OpenSSL has them.
    let all = "e1e093edf64344d51fdfb3d5570dc711 95fd73018d21bd36c330ad9f06a8b1e2b6ab6626 99696fb08fca9ea0ce2ea0fa9f17cd92c16000a39235033c9d4d856ab7ab51345f23cae44e929e98fa1457951bde2319 6c55dd23ff10c53295804ac1c0393e70592e31196a589fe6a41767a022de6de0e60515342676b389b050f146a097b0eec81ea024fcd73e5a31a5e000c36c2ac9";
    match out.unwrap().outcome {
        Outcome::Done(v) => assert!(v.as_str().unwrap().starts_with(all), "{v}"),
        _ => panic!("it did not end"),
    }
}

/// Lists that are each no larger than a service takes in one request. What
/// is counted is the JSON a list is sent as: its brackets, its commas, and a
/// letter that takes two bytes.
#[test]
fn a_list_is_cut_by_how_large_it_is_sent() {
    let p = Program::parse(
        r#"
use roles { owner }
main() -> Text { return "x" }
test "at most so large" {
  run main() as owner
  expect ["aaaa", "bbbb", "é", "c"].chunks_by_bytes(15) == [["aaaa", "bbbb"], ["é", "c"]]
  expect ["é", "c"].chunks_by_bytes(10).len == 1
  expect ["é", "c"].chunks_by_bytes(9).len == 2
  expect [1, 2, 3, 4, 5].chunks_by_bytes(5) == [[1, 2], [3, 4], [5]]
  expect [100000000, 1].chunks_by_bytes(3) == [[100000000], [1]]
  expect [1, 2, 3, 4, 5].chunks_by_bytes(500).flat_map(b => b.chunks(3)) == [[1, 2, 3], [4, 5]]
  expect range(1, 0).chunks_by_bytes(5).len == 0
}
"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{:?}", r.failures);
    }
}
