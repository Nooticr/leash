//! Numbers that need not be whole (SPEC §2, *Number*): written in a program,
//! worked out in decimal, and never cut to a whole one behind its back.

use leash::Program;

/// What `leash check` says of a program.
fn said(src: &str) -> String {
    match Program::parse(src) {
        Err(e) => e.join("\n"),
        Ok(_) => String::new(),
    }
}

/// Every test of a program, played: the names of those that failed, and why.
fn failed(src: &str) -> Vec<String> {
    let p = Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty(), "the program has no test");
    reports
        .into_iter()
        .filter(|r| !r.failures.is_empty())
        .map(|r| format!("{}: {}", r.name, r.failures.join("; ")))
        .collect()
}

/// What an expression is, written into a text by a program that has `n`, a
/// `Number` which is 3, and `xs`, two whole numbers in a `List<Number>`.
fn worth(e: &str) -> String {
    let src = format!(
        "workflow main(n: Number, xs: List<Number>) -> Text {{\n  return \"{{{e}}}\"\n}}\n"
    );
    let p = Program::parse(&src).unwrap_or_else(|m| panic!("{e}: {}", m.join("\n")));
    let given = serde_json::json!({"n": 3, "xs": [1, 2]});
    let run = leash::Engine::new(&p, leash::host::NoHost)
        .run(None, &given, &serde_json::json!({}), "")
        .unwrap();
    match run.outcome {
        leash::Outcome::Done(v) => v.as_str().unwrap_or_default().to_string(),
        other => format!("{other:?}"),
    }
}

#[test]
fn it_is_worked_out_in_decimal() {
    for (e, want) in [
        ("0.1 + 0.2", "0.3"),
        ("4.35 * 100", "435"),
        ("1.0 - 0.9", "0.1"),
        ("1 / 3.0", "0.333333333333333"),
        ("5.5 % 2", "1.5"),
        ("-0.5", "-0.5"),
        ("-2.5.abs", "2.5"),
        ("0.875.rounded(2)", "0.88"),
        ("2.5.round + 1", "4"),
        ("-0.5.floor", "-1"),
        ("3.2.ceil", "4"),
        ("1060.5.fixed(2)", "1060.50"),
        ("1234567.5.grouped(2)", "1,234,567.50"),
        ("0.875.percent(1)", "87.5%"),
        ("1.05.pow(2)", "1.1025"),
        ("1.4.min(2)", "1.4"),
        ("0.2.clamp(0.5, 1)", "0.5"),
        ("4.0.sqrt ?? 0", "2"),
        ("(-4.0).sqrt == none", "true"),
        ("\"0.87\".to_number ?? 0", "0.87"),
        ("\"1e-4\".to_number ?? 0", "0.0001"),
        ("\"1,340\".to_number == none", "true"),
        ("2 < 2.5", "true"),
        ("3 == 3.0", "true"),
        ("[3, 1.5, 2].sort", "[1.5,2,3]"),
        ("[0.1, 0.2, 3].sum", "3.3"),
        ("[0.5, 1.5].max ?? 0", "1.5"),
        ("[1, 2].map(x => x * 0.5).sum", "1.5"),
        ("[\"a\", \"bcd\"].sum_by(t => t.len / 2.0)", "2"),
        ("[0.5, 0.25].sort_by(x => x).first ?? 0", "0.25"),
    ] {
        assert_eq!(worth(e), want, "{e}");
    }
}

/// A value that turns out whole is held as whole numbers are: its type says
/// that dividing it is not a division of whole numbers.
#[test]
fn a_whole_one_is_still_a_number() {
    for (e, want) in [
        ("n / 2", "1.5"),
        ("n % 2", "1"),
        ("7 / n", "2.33333333333333"),
        ("(n + 0) / 2", "1.5"),
        ("xs.average ?? 0", "1.5"),
        ("xs.average() ?? 0", "1.5"),
        ("xs.map(x => x / 2)", "[0.5,1]"),
        (
            "Map { \"a\": n }.map_values(x => x / 2).get(\"a\") ?? 0",
            "1.5",
        ),
        ("(if n > 2 { n } else { 0.5 }) / 2", "1.5"),
        ("(match n { 3 => n / 2  _ => 0 })", "1.5"),
        ("[n, 1].first ?? 0", "3"),
        ("n.fixed(1)", "3.0"),
        ("n.rounded(1)", "3"),
        // Whole numbers divide as they did.
        ("7 / 2", "3"),
        ("[1, 2].average ?? 0", "2"),
        ("7.to_number / 2", "3.5"),
        ("7.0 / 2", "3.5"),
    ] {
        assert_eq!(worth(e), want, "{e}");
    }
}

#[test]
fn money_is_taken_at_a_rate() {
    for (e, want) in [
        ("(19.99 EUR) * 0.2", "4.00 EUR"),
        ("0.5 * 3 EUR", "1.50 EUR"),
        ("(10.00 EUR) * n", "30.00 EUR"),
        ("(19.99 EUR).times(0.2)", "4.00 EUR"),
        ("(1500 JPY).converted(0.0061, \"EUR\")", "9.15 EUR"),
        ("(10.00 EUR) * (1 / 3.0)", "3.33 EUR"),
        ("(1500 JPY).converted(\"0.0061\", \"EUR\")", "9.15 EUR"),
    ] {
        assert_eq!(worth(e), want, "{e}");
    }
}

/// Wherever a program may divide, a `Number` is divided as one.
#[test]
fn it_is_divided_the_same_everywhere() {
    let src = r#"
type Score { share: Number, seen: Int }

agent rater {
  provider: anthropic
  model: "claude-haiku-5-5"
  system: "You rate."
}

rule fair(s: Score) = s.share / 2 == 0.5

fn half(n: Number) -> Number { n / 2 }
fn halves(xs: List<Number>) -> List<Number> { xs.map(x => half(x)) }
fn first_of<T>(xs: List<T>) -> T? { xs.first }

impl Score {
  fn per_seen(self) -> Number { self.share / self.seen }
}

workflow main(n: Number) -> Number {
  s: Score = task rater {
    goal: "Rate {n / 2}"
    ensure s.share / 2 <= 0.5  else "small"
    ensure fair(s)             else "fair"
  }
  let t = (n, 1)
  let kept = first_of([n]) ?? 0
  let all = [half(n), t.0 / 2, kept / 2, s.per_seen()] + halves([n])
  let quarter = if s.share / 2 > 0.4 { s.share / 4 } else { 0 }
  return all.sum + quarter
}

test "all of them" {
  run main(n: 3)
  task rater returns Score { share: 1, seen: 2 }
  expect done
  expect result == 6.75
  expect result / 2 == 3.375
}
"#;
    assert_eq!(failed(src), Vec::<String>::new());
}

#[test]
fn a_mistake_is_said_before_the_run() {
    let main = |body: &str| format!("main(n: Number = 0.5) {{\n  {body}\n}}\n");
    for (src, want) in [
        (
            main("let x = [1, 2].at(n)\n  return \"{x}\""),
            "a Number, where an Int is expected",
        ),
        (
            main("return \"a\" + n"),
            "`+` cannot add a Text and a Number",
        ),
        (main("return \"{(5.00 EUR) + n}\""), "write its currency"),
        (
            main("return \"{(5.00 EUR) / n}\""),
            "an amount is not divided",
        ),
        (
            main("return \"{n.rond}\""),
            "a Number has no `.rond` (did you mean `round`?)",
        ),
        (main("return \"{0.1234567890123456}\""), "keeps 15 digits"),
        (
            "main(n: Float) {\n  return \"{n}\"\n}\n".into(),
            "a number that need not be whole is a `Number`",
        ),
    ] {
        let got = said(&src);
        assert!(got.contains(want), "{src}\nsays {got}");
    }
}

/// What a test says is held to the types, as the program is.
#[test]
fn a_test_is_held_to_the_types() {
    let src = |expect: &str| {
        format!("main(t: Text = \"ab\") {{\n  return t\n}}\n\ntest \"t\" {{\n  run main()\n  expect {expect}\n}}\n")
    };
    for (expect, want) in [
        (
            "result.lenn == 2",
            "a Text has no `.lenn` (did you mean `len`?)",
        ),
        ("result.len == \"2\"", "they are never equal"),
        ("result.average == 2", "a Text has no `.average`"),
    ] {
        let got = said(&src(expect));
        assert!(got.contains(want), "{expect} says {got}");
        assert!(got.contains(":7") || got.contains("line 7"), "{got}");
    }
    // What may be none is asked as if it were there: the test fails if not.
    assert_eq!(said(&src("result.to_int == 3")), "");
    assert_eq!(said(&src("result.to_int == none")), "");
}

/// What a tool, a model or a table writes is read as the number it is.
#[test]
fn what_comes_from_outside_is_a_number() {
    use serde_json::json;
    let p = Program::parse("main {\n  return \"\"\n}\n").unwrap();
    let number = leash::ast::Type::Number;
    let read = |v| leash::expr::conform_answer(&v, &number, &p.file);
    assert_eq!(read(json!(0.87)).unwrap(), json!(0.87));
    assert_eq!(read(json!(3.0)).unwrap(), json!(3));
    assert_eq!(read(json!("0.5")).unwrap(), json!(0.5));
    assert_eq!(read(json!(0.30000000000000004)).unwrap(), json!(0.3));
    assert!(read(json!("high")).is_err());
    // Fifteen digits, however large or small it is.
    assert_eq!(read(json!(6.02e23)).unwrap(), json!(6.02e23));
    assert_eq!(read(json!(1.5e-20)).unwrap(), json!(1.5e-20));
    assert_eq!(
        read(json!(1e18)).unwrap(),
        json!(1_000_000_000_000_000_000i64)
    );
    assert_eq!(read(json!(f64::MAX)).unwrap(), json!(1.79769313486231e308));
    let rows = r#"
type Row { name: Text, score: Number }
workflow main(t: Text) -> Number { return Row.from_csv(t).sum_by(r => r.score) }
test "csv" {
  run main(t: "name,score\na,0.1\nb,0.2\nc,3\n")
  expect result == 3.3
}
"#;
    assert_eq!(failed(rows), Vec::<String>::new());
}

/// A number is written with an exponent where it is far from one, and is
/// reckoned with, shown and written as any other.
#[test]
fn a_number_may_be_far_from_one() {
    let src = r#"
type Cell { v: Number }
main(n: Number = 6.02e23, j: Json = { v: 1.5e-20 }) -> Text {
  let v = Cell.from_json(j).v
  return "{n} {v} {n * v} {1e5} {2.5E-3} {1.0e+2} {-3e4} {n > 1e20} {v == 0} {j.jq(r".v * 2")}"
}
test "far from one" {
  run main()
  expect result == "6.02e23 1.5e-20 9030 100000 0.0025 100 -30000 true false 3e-20"
}
"#;
    assert_eq!(failed(src), Vec::<String>::new());
    let main = |e: &str| format!("main {{\n  let n = {e}\n  return \"{{n}}\"\n}}\n");
    // Beyond what a JSON number holds there is none.
    assert!(said(&main("1e309")).contains("`1e309`: a Number is under 1.8e308"));
    // `e` with nothing after it, or a word, is what it always was.
    for wrong in ["1e", "1ex", "1e5x", "1e+", "1e3 EUR"] {
        assert_ne!(said(&main(wrong)), "", "{wrong}");
    }
    let whole = "fn f(n: Int) -> Int { n }\nmain {\n  return \"{f(1e5)}\"\n}\n";
    assert!(said(whole).contains("is a Number, where an Int"));
}

/// What does not fit ends the step, and is not another number.
#[test]
fn a_number_too_large_stops_the_run() {
    let src = r#"
main(n: Number = 1e300) -> Text {
  let much = n * n
  return "{much}"
}
test "too large" {
  run main()
  expect failed "the number is too large"
}
test "a whole number keeps every digit" {
  run main(n: 1)
  expect 9007199254740991.to_number + 2 == 9007199254740993
  expect "{6.02e23.floor}" == ""
}
"#;
    let got = failed(src);
    assert!(
        got.len() == 1 && got[0].contains("6.02e23 is too large for an Int"),
        "{got:?}"
    );
}

/// A program that has a type of its own by that name keeps it.
#[test]
fn a_program_may_have_its_own_number() {
    let src = "type Number { digits: Text }\nmain {\n  let n = Number { digits: \"12\" }\n  return n.digits\n}\n";
    assert_eq!(said(src), "");
}

/// `1.0` is how many write a whole number in JSON: where an `Int` is wanted
/// it is read as the number it is, wherever the value comes in. `1.5` is not.
#[test]
fn a_whole_number_written_with_a_point_is_an_int() {
    let src = r#"
use roles { owner }
type Line { sku: Text, qty: Int, more: List<Int>, left: Int? }
enum Move { Up(by: Int)  Stay }
signal counted: Line
tools shop { url: "http://127.0.0.1:9"  tool line(sku: Text) -> Line reads "A line." }
main(n: Int, moves: List<Move>) -> Text {
  let up = moves.map(m => match m { Up(by) => by  Stay => 0 }).sum
  return "{n + up}"
}
workflow asks() -> Int {
  call line(sku: "a") -> l: Line
  wait for signal counted timeout 1d -> c
  return l.qty + l.more.sum + (c?.qty ?? 0)
}
workflow reads(t: Text) -> Text { return "{Line.from_json(t).qty}" }
test "a tool and a signal" {
  tool line returns Json.from_json(r"""{ "sku": "a", "qty": 2.0, "more": [1.0, 3], "left": null }""")
  run asks() as owner
  signal counted(Line { sku: "a", qty: 1, more: [] })
  expect result == 7
}
test "a text" { run reads(t: r"""{ "sku": "a", "qty": 2.0, "more": [1e1] }""") as owner  expect result == "2" }
workflow finds(t: Text) -> Int { return Json.from_json(t).at("qty")?.int ?? 0 }
test "a json" { run finds(t: r"""{ "qty": 2.0 }""") as owner  expect result == 2 }
test "a json of a half" { run finds(t: r"""{ "qty": 2.5 }""") as owner  expect result == 0 }
test "half is none" { run reads(t: r"""{ "sku": "a", "qty": 2.5, "more": [] }""") as owner  expect failed "expected Int, got 2.5" }
"#;
    let p = leash::Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(
            r.failures.is_empty(),
            "{}: {}",
            r.name,
            r.failures.join("\n")
        );
    }
    let given = |inputs: serde_json::Value| {
        leash::Engine::live(&p)
            .run(None, &inputs, &serde_json::json!({}), "owner")
            .unwrap()
            .outcome
    };
    let up = serde_json::json!([{"is": "Up", "by": 2.0}, {"is": "Stay"}]);
    match given(serde_json::json!({"n": 40.0, "moves": up})) {
        leash::Outcome::Done(v) => assert_eq!(v, serde_json::json!("42")),
        other => panic!("{other:?}"),
    }
    match given(serde_json::json!({"n": 40.5, "moves": []})) {
        leash::Outcome::Failed(why) => {
            assert!(why.contains("input `n`: expected Int, got 40.5"), "{why}")
        }
        other => panic!("{other:?}"),
    }
}
