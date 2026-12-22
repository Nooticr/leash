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
