//! `order.jq(r".lines | map(.qty) | add")`: a jq program asked of a value,
//! read before the run and held to its limits. What jq itself gives is tested
//! beside it, in `src/jq/tests.rs`.

use leash::{Engine, Outcome, Program};
use std::time::{Duration, Instant};

fn errors(src: &str) -> String {
    Program::parse(src).err().unwrap_or_default().join("\n")
}

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn played(src: &str) {
    let reports = accepted(src).test();
    assert!(!reports.is_empty());
    for r in reports {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

fn run(src: &str) -> Result<serde_json::Value, String> {
    let none = serde_json::json!({});
    let out = Engine::live(&accepted(src)).run(None, &none, &none, "owner");
    match out.map_err(|e| e.to_string())?.outcome {
        Outcome::Done(v) => Ok(v),
        other => Err(format!("{other:?}")),
    }
}

/// `body` with an order `o` to ask.
fn with_order(body: &str) -> String {
    format!(
        r#"use roles {{ owner }}
type Line {{ sku: Text  qty: Int  price: Money }}
type Order {{ id: Int  lines: List<Line>  note: Text? }}
main() -> Text {{
  let o = Order {{ id: 7  lines: [Line {{ sku: "a"  qty: 2  price: 3.50 EUR }}, Line {{ sku: "b"  qty: 5  price: 1 EUR }}] }}
  {body}
}}
"#
    )
}

fn gives(expr: &str, wanted: &str) {
    let src = with_order(&format!("return \"{{{expr}}}\""));
    assert_eq!(run(&src), Ok(serde_json::json!(wanted)), "{expr}");
}

#[test]
fn is_asked_of_any_value() {
    // A record, a list, a map, a number, a `Json`.
    gives(r#"o.jq(r".lines | map(.qty) | add")?.int ?? 0"#, "7");
    gives(
        r#"o.lines.jq(r"""map(.sku) | join("-")""")?.text ?? "none""#,
        "a-b",
    );
    gives(r#"Map { "x": 1, "y": 2 }.jq(r"add")?.int ?? 0"#, "3");
    gives(r#"o.id.jq(r". * 2")?.int ?? 0"#, "14");
    gives(
        r#"Json.from_json("[1, [2]]").jq(r"flatten | length")?.int ?? 0"#,
        "2",
    );
    // What gives nothing, or null, is none.
    gives(r#"o.jq(r".note").exists"#, "false");
    gives(r#"o.jq(r"empty").exists"#, "false");
    // Every value, in a list.
    gives(r#"o.jq_all(r".lines[].sku").len"#, "2");
    gives(r#"o.jq_all(r"empty").len"#, "0");
    // A value made with a type again.
    let src = with_order(
        r#"let first = Line.from_json(o.jq(r".lines | max_by(.qty)") ?? Json.from_json("{}"))
  return "{first.sku} {first.price}""#,
    );
    assert_eq!(run(&src), Ok(serde_json::json!("b 1.00 EUR")));
}

#[test]
fn what_comes_with_the_run_is_given_by_name() {
    gives(
        r#"o.jq_all(r".lines[] | select(.qty > $least) | .sku", least: 3).len"#,
        "1",
    );
    gives(
        r#"o.jq(r"{ id, $by, n: ($lines | length) } | tojson", by: "ana", lines: o.lines)?.text ?? """#,
        r#"{"id":7,"by":"ana","n":2}"#,
    );
    // One that is not there is null.
    gives(
        r#"o.jq(r"$note == null", note: o.note)?.bool ?? false"#,
        "true",
    );
}

#[test]
fn may_be_written_over_several_lines() {
    let src = with_order(
        r#"let said = o.jq(r"""
    # one text for each line of the order
    .lines
    | map("\(.sku) x \(.qty)")
    | join(", ")
  """)
  return said?.text ?? "none""#,
    );
    assert_eq!(run(&src), Ok(serde_json::json!("a x 2, b x 5")));
}

#[test]
fn a_mistake_in_it_is_said_before_the_run() {
    for (expr, why) in [
        (
            r#"o.jq(r"mpa(.qty)")"#,
            "jq has no function `mpa` (did you mean `map`?)",
        ),
        (r#"o.jq(r"map(.qty")"#, "expected `)`, found its end"),
        (
            r#"o.jq(r"$leest", least: 3)"#,
            "nothing gives `$leest` a value (did you mean `least`?)",
        ),
        (r#"o.jq(r"now")"#, "give it the moment"),
        (r#"o.jq(r"$x", x: 1, x: 2)"#, "given `x` twice"),
        (r#"o.jq()"#, "takes a jq program"),
        (r#"o.jq(r".id", 3)"#, "takes a jq program"),
        (
            r#"o.jq(r"join(\"-\")")"#,
            "one that holds quotes is written between three",
        ),
        (
            r#"o.jq(r".a["b"]")"#,
            "one that holds quotes is written between three",
        ),
        (
            r#"o.jq(r"join("-")")"#,
            "one that holds quotes is written between three",
        ),
        (r#"o.jq("{o.id}")"#, "A jq program is a raw text"),
        (
            r#""[1]".jq(r".[0]")"#,
            "`Json.from_json(it)` reads the JSON it holds",
        ),
        (r#"o.note.jq(r".")"#, "which may be none"),
        (
            r#"o.jq(o.lines.map(l => l.sku).join(" "))"#,
            "is written where it is asked",
        ),
    ] {
        let said = errors(&with_order(&format!("let v = {expr}\n  return \"x\"")));
        assert!(!said.is_empty() && said.contains(why), "{expr}: {said}");
    }
}

/// Each is shown at its own word, in a text of one line or of several.
#[test]
fn a_mistake_is_shown_at_its_word() {
    let dir = std::env::temp_dir().join(format!("leash-jq-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.leash");
    let src = with_order(
        r#"let a = o.jq(r".lines | mpa(.qty)")
  let b = o.jq(r"""
    .lines
    | map(.qty)
    | ad
  """)
  let c = o.jq(r"map(.qty")
  return "x""#,
    );
    std::fs::write(&file, &src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(["check", &file.to_string_lossy()])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    for wanted in [
        "  let a = o.jq(r\".lines | mpa(.qty)\")\n         |                           ^^^\n",
        "    | ad\n         |       ^^\n",
        "  let c = o.jq(r\"map(.qty\")\n         |                          ^\n",
    ] {
        assert!(said.contains(wanted), "{said}");
    }
}

/// What it gives is as trusted as what it was asked of, and what it was given.
#[test]
fn text_from_outside_stays_so() {
    let src = |why: &str| {
        format!(
            r#"use roles {{ owner }}
type Ticket {{ id: Int  body: Text untrusted }}
api shop {{ url: "https://shop.example"  tool refund(id: Int, why: Text) -> Text post "/refunds" "Refund." }}
main(t: Ticket) -> Text {{
  let own = Json.from_json("{{}}")
  let why = {why}
  call refund(id: 1, why: why) -> r: Text
  return r
}}
"#
        )
    };
    for why in [
        r#"t.jq(r".body")?.text ?? "none""#,
        r#"own.jq(r"$body | ascii_downcase", body: t.body)?.text ?? "none""#,
        r#"t.jq_all(r".body").map(b => b.text ?? "").join(" ")"#,
    ] {
        let said = errors(&src(why));
        assert!(said.contains("is untrusted text"), "{why}: {said}");
    }
    let said = errors(&src(
        r#"own.jq(r"""$n // "late" """, n: "a")?.text ?? "none""#,
    ));
    assert!(said.is_empty(), "{said}");
}

#[test]
fn stays_within_the_limits_of_the_program() {
    let src = |policy: &str, body: &str| {
        format!("use roles {{ owner }}\npolicy {{ {policy} }}\nmain() -> Text {{\n  let o = Json.from_json(\"[1]\")\n  {body}\n}}\n")
    };
    let endless = r#"return o.jq(r"last(repeat(1))")?.text ?? "none""#;
    let said = run(&src("limit steps 100000", endless)).unwrap_err();
    assert!(said.contains("limit steps"), "{said}");
    // The time around it stops it too.
    let began = Instant::now();
    let timed = src(
        "limit steps unlimited",
        r#"x = try within 1s {
    let n = o.jq(r"last(repeat(1))")
    yield "it ended"
  } on fail { skip }
  return x ?? "stopped""#,
    );
    assert_eq!(run(&timed), Ok(serde_json::json!("stopped")));
    assert!(began.elapsed() < Duration::from_secs(20));
}

/// A failure of it is a failure of the step, which the program may hear of.
#[test]
fn fails_as_a_step_does() {
    let said = run(&with_order(
        r#"return o.jq(r"""error("no price")""")?.text ?? "none""#,
    ));
    assert!(
        said.as_ref().unwrap_err().contains("jq: no price"),
        "{said:?}"
    );
    let said = run(&with_order(r#"return o.jq(r".lines[]")?.text ?? "none""#));
    assert!(said.unwrap_err().contains("`.jq_all(…)` gives them all"));
}

/// A program that has a method of the name for its type keeps it.
#[test]
fn a_method_of_the_program_wins() {
    played(
        r#"use roles { owner }
type Page { text: Text }
trait Asked { fn jq(self, what: Text) -> Text }
impl Asked for Page { fn jq(self, what: Text) -> Text = "{what} of {self.text}" }
main() -> Text { return Page { text: "a" }.jq("title") }
test "t" { run main() as owner  expect result == "title of a" }
"#,
    );
}

/// A value of the language that doubles is refused before it takes the room of
/// everything that is played beside it.
#[test]
fn a_value_that_doubles_ends_its_run_only() {
    for (expr, fns) in [
        (
            r#"twice("ab", 60).len"#,
            r#"fn twice(t: Text, n: Int) -> Text = if n == 0 { t } else { twice("{t}{t}", n - 1) }"#,
        ),
        (
            r#"twice("ab", 60).len"#,
            r#"fn twice(t: Text, n: Int) -> Text = if n == 0 { t } else { twice(t + t, n - 1) }"#,
        ),
        (
            r#"twice("ab", 60).len"#,
            r#"fn twice(t: Text, n: Int) -> Text = if n == 0 { t } else { twice(t.replace("b", "bbbb"), n - 1) }"#,
        ),
        (
            r#"twice(["ab"], 60).len"#,
            r#"fn twice(t: List<Text>, n: Int) -> List<Text> = if n == 0 { t } else { twice([t.join(","), t.join(",")], n - 1) }"#,
        ),
        (
            "grow(T { kids: [] }, 40).kids.len",
            "type T { kids: List<T> }\nfn grow(t: T, n: Int) -> T = if n == 0 { t } else { grow(T { kids: [t, t] }, n - 1) }",
        ),
    ] {
        let src = format!("use roles {{ owner }}\n{fns}\nmain() -> Text {{\n  let v = {}\n  return \"{{v}}\"\n}}\n", expr.trim_end_matches(".len").trim_end_matches(".kids"));
        let said = run(&src).unwrap_err();
        assert!(said.contains("512 million bytes"), "{fns}: {said}");
    }
}

/// The functions of numbers that few use give what jq 1.8 gives.
#[test]
fn the_rarer_functions_of_a_number() {
    for (of, wanted) in [
        ("[1, 0.5, 2] | map(sinh, cosh, tanh, asinh)", "[1.1752011936438,1.54308063481524,0.761594155955765,0.881373587019543,0.521095305493747,1.12762596520638,0.46211715726001,0.481211825059603,3.62686040784702,3.76219569108363,0.964027580075817,1.44363547517881]"),
        ("[0.5 | asin, acos, atanh, expm1, log1p]", "[0.523598775598299,1.0471975511966,0.549306144334055,0.648721270700128,0.405465108108164]"),
        ("[10 | logb, significand, frexp, modf]", "[3,1.25,[0.625,4],[0,10]]"),
        ("[ldexp(3; 2), scalb(3; -1), copysign(3; -1), fdim(5; 3), drem(10; 3), fma(2; 3; 4)]", "[12,1.5,-3,2,1,10]"),
    ] {
        gives(&format!("Json.from_json(\"1\").jq(r\"{of}\") ?? 0"), wanted);
    }
    // One that is without end is no number of the language.
    let src = with_order("return \"{o.id.jq(r\". - 7 | atanh, (. + 1 | atanh)\") ?? 0}\"");
    let said = run(&src);
    assert!(said.is_ok() || said.unwrap_err().contains("without end"));
}
