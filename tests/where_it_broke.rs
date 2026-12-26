//! Where a failure began (`path`, `at`, `step`) and what the engine calls the
//! ones it finds itself (`code`): SPEC section 6, *What failed, as a value*
//! and *The engine's own codes*.

use leash::{Engine, Outcome, Program};
use serde_json::{json, Value};

fn load(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("{}", e.join("\n")))
}

fn plays(src: &str) {
    for r in load(src).test() {
        assert!(r.failures.is_empty(), "{}: {:?}", r.name, r.failures);
    }
}

fn scratch(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("leash-where-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name).to_string_lossy().to_string();
    let _ = std::fs::remove_file(&p);
    p
}

/// The data of the run's end, as the journal has it.
fn broke(src: &str, name: &str) -> Value {
    let p = load(src);
    let journal = scratch(name);
    let run = Engine::live(&p)
        .journal(&journal)
        .run(None, &json!({}), &json!({}), "owner")
        .unwrap();
    assert!(matches!(run.outcome, Outcome::Failed(_)));
    last(&journal, "run.failed")
}

fn last(journal: &str, kind: &str) -> Value {
    let text = std::fs::read_to_string(journal).unwrap();
    let mut events = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok());
    let found = events.rfind(|e| e["kind"] == kind);
    found.unwrap_or_else(|| panic!("no {kind}"))["data"].clone()
}

/// One of each that the engine finds itself, read by the program that ran it.
const EACH: &str = r#"
use roles { owner }

type Small = Int { require it < 5 else "too big" }
type Row { n: Int }

api shop {
  url: "https://shop.example"
  tool pay(id: Int) -> Row  get "/pay/{id}"  "Pays."
    require id > 0 else "no such one"
  tool keep(id: Int) -> Text  once by id  post "/keep"  "Keeps it."
}

policy { approve tool_call shop.keep by owner }

workflow inner(n: Int) -> Int {
  if n == 1 { fail "no stock" as validation code "out_of_stock" }
  if n == 2 { fail "plain" }
  if n == 3 { ensure n > 5 else "too small" }
  if n == 4 { let r = Row.from_json("[1]")  return r.n }
  if n == 5 { call pay(id: n) -> p: Row  return p.n }
  if n == 6 { return [1, 2].at(n) }
  if n == 7 { let s: Small = n + 1  return s }
  if n == 8 { return 10 / (n - 8) }
  if n == 9 { ask owner -> ok: Bool { label: "Go?" timeout 1h then abort } }
  if n == 10 { repeat up to 3 until n > 100 { say "again" } }
  if n == 11 { call pay(id: n - 11) -> p: Row  return p.n }
  if n == 12 { call keep(id: n) -> t: Text }
  return n
}

main(n: Int = 1) -> Text {
  got = try within 1d { run inner(n) -> v  yield v } on fail { skip }
  let f = work(got).failure
  if f == none { return "{got ?? 0}" }
  return "{f.code ?? "-"} {f.step ?? "-"} {f.path ?? "-"} {f.at ?? "-"}"
}
"#;

#[test]
fn each_failure_the_engine_finds_has_a_code_and_a_place() {
    let line = |what: &str| 1 + EACH.lines().position(|l| l.contains(what)).unwrap();
    // (the input, what is scripted, the code, the step, the end of its path)
    let all = [
        (1, "", "out_of_stock", "-", "fail"),
        (2, "", "-", "-", "fail"),
        (3, "", "ensure_failed", "-", "ensure"),
        (4, "", "wrong_type", "r", "r"),
        (5, "tool pay fails \"503 busy\"", "-", "p", "p"),
        (
            5,
            "tool pay fails \"connection reset by peer\"",
            "connection_lost",
            "p",
            "p",
        ),
        (5, "tool pay fails \"timed out\"", "timed_out", "p", "p"),
        (6, "", "expression", "-", "return"),
        (7, "", "wrong_type", "s", "s"),
        (8, "", "expression", "-", "return"),
        (9, "later 1h", "timed_out", "ok", "ok"),
        (10, "", "limit_reached", "-", "repeat"),
        (11, "", "not_allowed", "p", "p"),
        (12, "answer t with reject as owner", "rejected", "t", "t"),
    ];
    let mut src = EACH.to_string();
    for (k, (n, script, code, step, last)) in all.iter().enumerate() {
        let at = line(&format!("if n == {n} "));
        src += &format!(
            "test \"{k}\" {{\n  run main(n: {n}) as owner\n  {script}\n  expect result == \"{code} {step} main/inner[0][0]/{last} main.leash:{at}\"\n}}\n"
        );
    }
    plays(&src);
}

const DEEP: &str = r#"
use roles { owner }

workflow pay(n: Int) -> Int {
  ensure n != 2 else "two is refused"
  return n
}

workflow order(n: Int) -> Int {
  run pay(n) -> paid
  return paid
}
"#;

fn deep(rest: &str) -> String {
    format!("{DEEP}{rest}")
}

fn at_ensure(d: &Value, path: &str) {
    assert_eq!(d["path"], path, "{d}");
    assert_eq!(d["at"], "main.leash:5", "{d}");
    assert_eq!(d["code"], "ensure_failed", "{d}");
}

#[test]
fn it_is_the_innermost_step_through_everything_that_hands_it_on() {
    let all = [
        ("run order(2) -> x  return x", "main/order/pay/ensure"),
        (
            "for n in [1, 2, 3] { run order(n) -> x }  return 0",
            "main/order[1]/pay/ensure",
        ),
        (
            "for n in [1, 2] parallel 2 { run order(n) -> x }  return 0",
            "main/order[1]/pay/ensure",
        ),
        (
            "parallel { run order(1) -> a  run order(2) -> b }  return a + b",
            "main/order/pay/ensure",
        ),
        (
            "x = race { run order(2) -> a  yield a } or { wait 1h  yield 0 }  return x",
            "main/order[0]/pay/ensure",
        ),
        (
            "x = try { run order(2) -> a  yield a } on fail { retry 1  abort }  return x",
            "main/order[1]/pay/ensure",
        ),
        (
            "x = try within 1h { run order(2) -> a  yield a } on fail { abort }  return x",
            "main/order[0][0]/pay/ensure",
        ),
        (
            "if 1 < 2 { repeat up to 2 until 1 > 2 { run order(2) -> a } }  return 0",
            "main/order[0]/pay/ensure",
        ),
    ];
    for (k, (steps, path)) in all.iter().enumerate() {
        let src = deep(&format!("main() -> Int {{ {steps} }}\n"));
        let d = broke(&src, &format!("deep-{k}.jsonl"));
        at_ensure(&d, path);
    }
}

/// Several fail with the same words: each has its own place.
#[test]
fn the_same_words_from_several_places_are_told_apart() {
    plays(&deep(
        r#"
main() -> Text {
  got = for n in [2, 1, 2] parallel 3 isolated as lost with failure { run order(n) -> x  yield x }
  return lost.map((i, f) => "{i}:{f.path ?? ""}").join(" ")
}
test "each its own" {
  run main() as owner
  expect result == "1:main/order[0]/pay/ensure 3:main/order[2]/pay/ensure"
}
"#,
    ));
}

/// What a program hands on keeps where it began, and what a section reads.
#[test]
fn a_failure_read_and_failed_with_again_keeps_its_place() {
    let src = deep(
        r#"
main() -> Int {
  got = try { run order(2) -> x  yield x } on fail { skip }
  if got == none { fail work(got).failure ?? Failure { kind: "other", reason: "?" } }
  return got
}
"#,
    );
    at_ensure(&broke(&src, "again.jsonl"), "main/order[0]/pay/ensure");
    plays(&deep(
        r#"
main() -> Int {
  got = try { run order(2) -> x  yield x } on fail when failure_code == "ensure_failed" {
    notify owner "{failure_at}, {failure_path}, {failure_step}."
    skip
  }
  return got ?? 0
}
test "told" { run main() as owner  expect result == 0  expect notified owner "main.leash:5, main/order[0]/pay/ensure, ." }
"#,
    ));
}

/// A run that waited and is played again from its journal, in another
/// process, reads the same of what had failed before.
#[test]
fn a_run_taken_up_again_reads_the_same() {
    let src = deep(
        r#"
workflow all(how: Int) -> Int {
  if how == 1 { x = race { run order(2) -> a  yield a } or { wait 1h  yield 0 }  return x }
  if how == 2 { parallel { run order(2) -> a  run order(1) -> b }  return a }
  run order(2) -> c
  return c
}
main(how: Int = 0) -> Text {
  got = try { run all(how) -> x  yield x } on fail { skip }
  ask owner -> ok: Bool { label: "Go on?" }
  let f = work(got).failure
  return "{f?.code ?? "-"} {f?.path ?? "-"} {f?.at ?? "-"}"
}
"#,
    );
    let p = load(&src);
    let ends = ["order", "order[0]", "order"];
    for (how, end) in ends.iter().enumerate() {
        let journal = scratch(&format!("taken-{how}.jsonl"));
        let play = || {
            Engine::live(&p)
                .journal(&journal)
                .run(None, &json!({ "how": how }), &json!({}), "owner")
                .unwrap()
        };
        assert!(matches!(play().outcome, Outcome::Waiting));
        let ask = last(&journal, "ask.waiting");
        assert!(ask.is_object());
        // (On a thread of its own: nothing the first left is read there.)
        let said = std::thread::scope(|sc| {
            let again = sc.spawn(|| {
                leash::answer(
                    &journal,
                    ask["id"].as_str().unwrap(),
                    "provide",
                    Some(json!(true)),
                    "owner",
                )
                .unwrap();
                play().outcome
            });
            again.join().unwrap()
        });
        let Outcome::Done(v) = said else {
            panic!("{said:?}")
        };
        let want = format!("ensure_failed main/all[0]/{end}/pay/ensure main.leash:5");
        assert_eq!(v, json!(want), "{how}");
    }
}

/// What fails while the work is put right is told, and is not where it broke.
#[test]
fn an_undo_that_fails_does_not_take_the_place() {
    let src = deep(
        r#"
main() -> Int {
  say "booked"
  undo { let n = [1].at(9)  say "let go of {n}" }
  run order(2) -> x
  return x
}
"#,
    );
    let d = broke(&src, "undo.jsonl");
    at_ensure(&d, "main/order/pay/ensure");
    assert!(d["reason"].as_str().unwrap().contains("not put right"));
}

/// A value of the run that a setting does not take is something that cannot
/// be worked out: it has the code of one, wherever the setting stands, and an
/// `on fail when failure_code == "expression"` is about it too.
#[test]
fn a_value_a_setting_does_not_take_has_the_code_of_what_cannot_be_worked_out() {
    let steps = [
        (
            "let xs = for i in [1, 2] parallel n { yield i }",
            "parallel",
        ),
        (
            "let xs = for i in [1, 2] parallel 2 first n { yield i }",
            "first",
        ),
        (
            "repeat up to n until d > 1h { say \"once\" }",
            "repeat up to",
        ),
        ("wait until t", "wait until"),
        ("let r = random(5, n)", "random"),
        ("r = try within d { yield 1 } on fail { abort }", "within"),
    ];
    for (step, word) in steps {
        let src = format!(
            r#"
use roles {{ owner }}
workflow inner(n: Int, d: Duration, t: Text) -> Int {{
  {step}
  return 1
}}
main() -> Text {{
  got = try {{ run inner(-3, 0s - 3s, "nonsense") -> v  yield v }}
    on fail when failure_code == "expression" {{ notify owner "told"  skip }}
    on fail {{ skip }}
  let f = work(got).failure
  return "{{f?.code ?? "-"}}"
}}
"#
        );
        let p = load(&src);
        let run = Engine::live(&p)
            .without_sleeping()
            .run(None, &json!({}), &json!({}), "owner")
            .unwrap();
        let Outcome::Done(v) = run.outcome else {
            panic!("`{word}`: {:?}", run.outcome)
        };
        assert_eq!(v, json!("expression"), "{word}: {step}");
    }
}
