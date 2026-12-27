//! The clock of a test: what a short `wait`, a long one and a `later` do to
//! it. And what a test says of what a run makes once (`uuid`, `random`,
//! `run_id`), to which of its runs a `given` belongs, and what the `when` of a
//! line reads.

use leash::{Program, Value};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(said.contains(why), "refused, but not for `{why}`:\n{said}");
}

/// Every test of the program, by its name and with what failed. One whose
/// name begins with `not:` must fail, and say what follows ` ~ ` in it.
fn played(src: &str) {
    for r in accepted(src).test() {
        let said = r.failures.join("\n");
        match r.name.strip_prefix("not: ") {
            None => assert!(said.is_empty(), "test \"{}\":\n{said}", r.name),
            Some(name) => {
                let why = name.split(" ~ ").nth(1).expect("what it must say");
                assert!(said.contains(why), "test \"{name}\" said:\n{said}");
            }
        }
    }
}

#[test]
fn a_wait_of_an_hour_or_less_goes_by_and_the_clock_with_it() {
    played(
        r#"
use roles { owner }
api s { url: "https://s.example"  tool look(job: Text) -> Text reads get "/{job}" "How it stands." }
workflow hour() -> Text {
  let a = now()
  wait 1h
  let b = now()
  return "{a.minutes_until(b)}"
}
workflow patient(tries: Int = 10) -> Text {
  let began = now()
  out = repeat until spent >= 60 || round == tries untold {
    wait 20m
    let at = now()
    let spent = began.minutes_until(at)
    yield "round {round}, {spent} minutes"
  }
  return out
}
workflow beside() -> Text {
  let a = now()
  let each = for m in [10, 30, 20] parallel 3 { wait m * 1m  yield m }
  let b = now()
  return "{each} {a.minutes_until(b)}"
}
workflow first() -> Text {
  r = race { wait 50m  yield "slow" } or { wait 10s  yield "quick" }
  return r
}
workflow far() -> Text { wait 2h  return "over" }
workflow polls() -> Text {
  r = race {
    follow look(job: "a") -> now: Text every 1s for 60s until now == "DONE"
    yield now
  } or { wait 30s  yield "TIMED OUT" }
  return r
}
workflow asked() -> Text {
  r = race { ask owner -> ok: Text { label: "Go on?" }  yield ok } or { wait 10m  yield "nobody" }
  return r
}

test "an hour" { run hour() as owner  expect result == "60" }
test "in the third round" { run patient() as owner  expect result == "round 3, 60 minutes" }
test "side by side it is as long as the longest" { run beside() as owner  expect result == "[10,30,20] 30" }
test "the shorter comes first" { run first() as owner  expect result == "quick" }
test "a longer one is waited for" { run far() as owner  expect waiting }
// At 0, 1, ... 30: the last at the moment the time is up, and of two ways that end together the first counts.
test "looks go by in a race too" { run polls() as owner  tool look returns "RUNNING"  expect result == "TIMED OUT"  expect called look 31 times }
// Somebody could answer first: the test says what comes, a person or the time.
test "a question is not run out on" { run asked() as owner  expect waiting }
test "answered" { run asked() as owner  answer ok with provide "yes"  expect result == "yes" }
test "or nobody" { run asked() as owner  later 10m  expect result == "nobody" }
"#,
    );
}

#[test]
fn a_test_that_says_later_says_all_of_the_time() {
    played(
        r#"
use roles { owner }
workflow remind() -> Text {
  wait 50m
  say "too late"
  return "x"
}
workflow steps() -> Text {
  let a = now()
  ask owner -> ok: Text { label: "Go on?" }
  let b = now()
  return "{ok} {a.minutes_until(b)}"
}
workflow both() -> Text {
  parallel {
    ask owner -> ok: Text { label: "Go on?" }
  } and {
    wait 10m
    wait 10m
    let done = now()
  }
  return "{ok} {started.minutes_until(done)}"
}
test "not yet" { run remind() as owner  later 49m  expect waiting  expect !said "too late" }
test "now" { run remind() as owner  later 50m  expect done }
test "in two times" { run remind() as owner  later 25m  later 25m  expect done }
test "an answer after a time" { run steps() as owner  later 90m  answer ok with provide "yes"  expect result == "yes 90" }
// The question was open before the time went by: all of it does.
test "past a question that was open already" {
  run both() as owner
  later 30m
  answer ok with provide "yes"
  expect result == "yes 20"
}
"#,
    );
}

#[test]
fn what_is_read_of_a_run_that_gave_nothing_fails_and_says_why() {
    played(
        r#"
use roles { owner }
workflow asks() -> Text? { ask owner -> ok: Text { label: "Go on?" }  return none }
workflow fails(n: Int = 0) -> Text { if n == 0 { fail "no such order" }  return "x" }
workflow empty() -> Text? { return none }
test "it gave none" { run empty() as owner  expect result == none }
test "not: it waits ~ the run is waiting" { run asks() as owner  expect result == none }
test "not: it failed ~ no such order" { run fails() as owner  expect result == "x" }
"#,
    );
}

#[test]
fn a_run_makes_a_number_and_its_own_name_once() {
    let src = r#"
use roles { owner }
workflow draw(xs: List<Text>) -> Text {
  let n = random(1, xs.len)
  let me = run_id()
  return "{xs.at(n)} {me}"
}
workflow many() -> List<Int> {
  let all = for i in range(1, 3) { let n = random(1, 6)  yield n }
  return all
}
workflow named() -> Text { let id = uuid()  return id }
workflow other() -> Text { return "x" }

test "said" { run draw(xs: ["a", "b", "c"]) as owner  given n = 2  given me = "run-1"  expect result == "b run-1" }
test "said one after the other" { run many() as owner  given n = [6, 1, 3]  expect result == [6, 1, 3] }
test "drawn between the two" { run many() as owner  expect result.all(n => n >= 1 && n <= 6) }
test "not: past the end ~ never draws" { run draw(xs: ["a", "b", "c"]) as owner  given n = 4  expect done }
test "not: of nothing ~ there is no number between them" { run draw(xs: []) as owner  expect done }
test "not: no number ~ draws an Int" { run draw(xs: ["a"]) as owner  given n = "one"  expect done }

test "given to the run above it" {
  run named() as owner
  given id = "u-1"
  expect result == "u-1"
  run other() as owner
  expect done
}
test "and to each its own" {
  run named() as owner
  given id = "u-1"
  expect result == "u-1"
  run named() as owner
  given id = "u-2"
  expect result == "u-2"
}
"#;
    played(src);
    // The same each time it is played, so that a snapshot holds.
    let twice: Vec<Vec<Value>> = (0..2)
        .map(|_| {
            let all = accepted(src).test();
            let of = all.iter().find(|r| r.name == "drawn between the two");
            let journal = of.expect("played").journal.iter();
            let drawn = journal.filter(|e| e["kind"] == "random.drawn");
            drawn.map(|e| e["data"]["value"].clone()).collect()
        })
        .collect();
    assert_eq!(twice[0].len(), 3);
    assert_eq!(twice[0], twice[1]);

    let wf = |line: &str| format!("workflow w(xs: List<Int>) -> Int {{\n  {line}\n  return n\n}}");
    refused(&wf("let n = random(6)"), "or a number between two");
    refused(&wf("let n = random(1, 6) + 1"), "is a step of its own");
    refused(
        &wf("let n = random(1, \"six\")"),
        "the last number `random` may draw is a Text",
    );
    refused(&wf("let n = random(1, m)"), "`m`");
    refused(&wf("let n = 1 + random(1, 6)"), "`let n = random(1, 6)`");
}

#[test]
fn the_when_of_a_line_is_read_as_what_stands_there() {
    played(
        r#"
use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
api s {
  url: "https://s.example"
  tool send(blocks: List<Json>) -> Text post "/m" "Sends."
  tool send_one(block: Json) -> Text post "/n" "Sends."
}
workflow many() -> Text { call send(blocks: [{ text: "hello" }]) -> r: Text  return r }
workflow one() -> Text { call send_one(block: { text: "hello" }) -> r: Text  return r }
workflow say_of(page: Json) -> Text {
  task look -> r: Text { by: a  goal: "Say what this is: {page.to_text}"  ensure r != "" }
  return r
}
test "a list of Json" {
  run many() as owner
  tool send when blocks.any(b => (b.at("text")?.text ?? "") == "hello") returns "sent"
  expect result == "sent"
}
test "one Json" {
  run one() as owner
  tool send_one when (block.at("text")?.text ?? "") == "hello" returns "sent"
  expect result == "sent"
}
test "of a task" {
  run say_of(page: { kind: "recipe" }) as owner
  task look when (page.at("kind")?.text ?? "") == "recipe" returns "A recipe."
  expect result == "A recipe."
}
"#,
    );
    let src = |when: &str| {
        format!(
            r#"use roles {{ owner }}
api s {{ url: "https://s.example"  tool send(n: Int) -> Text post "/m" "Sends." }}
main() -> Text {{ call send(n: 1) -> r: Text  return r }}
test "t" {{ run main() as owner  tool send when {when} returns "sent"  expect done }}"#
        )
    };
    accepted(&src("n > 0"));
    refused(&src("n"), "the `when` of `tool send`");
    refused(&src("n.upper == \"X\""), "an Int has no `.upper`");
}

#[test]
fn two_moments_are_put_in_order_to_the_second() {
    played(
        r#"
use roles { owner }
main(a: Text, b: Text) -> Text { return "{a.is_before(b)} {b.is_before(a)}" }
workflow apart(a: Text, b: Text) -> Int { return a.seconds_until(b) }
test "59 seconds" { run main(a: "2027-03-01T09:00:00Z", b: "2027-03-01T09:00:59Z") as owner  expect result == "true false" }
test "of two zones" { run main(a: "2027-03-01T09:00:00Z", b: "2027-03-01T09:30:00+01:00") as owner  expect result == "false true" }
test "the same" { run main(a: "2027-03-01T09:00:00Z", b: "2027-03-01T10:00:00+01:00") as owner  expect result == "false false" }
test "of days" { run main(a: "2027-03-01", b: "2027-03-02") as owner  expect result == "true false" }
test "apart" { run apart(a: "2027-03-01T09:00:59Z", b: "2027-03-01T09:00:00Z") as owner  expect result == 0 - 59 }
test "not: one of each ~ two days or two moments" { run main(a: "2027-03-01", b: "2027-03-02T09:00:00Z") as owner  expect done }
"#,
    );
    refused(
        "main(a: Text, b: Text) -> Bool { return a < b }",
        "`a.is_before(b)` says that `b` is later",
    );
}

#[test]
fn an_empty_text_where_there_may_be_none_is_none() {
    played(
        r#"
use roles { owner }
agent a { provider: anthropic  model: "claude-haiku-5-5" }
workflow maybe() -> Text {
  task look -> r: Text? { by: a  goal: "Quote the price, if the page has one"  ensure (r ?? "x").words <= 5 }
  return r ?? "NONE"
}
workflow kept() -> Text {
  task look2 -> r: Text? { by: a  goal: "Quote the price, if the page has one"  empty: ok  ensure (r ?? "x").words <= 5 }
  return "[{r ?? "NONE"}]"
}
test "none" { run maybe() as owner  task look returns "  "  expect result == "NONE" }
test "words" { run maybe() as owner  task look returns "9 euros"  expect result == "9 euros" }
test "where an empty one is meant" { run kept() as owner  task look2 returns ""  expect result == "[]" }
"#,
    );
}

#[test]
fn what_is_written_another_way_is_told_the_way() {
    // A person gives a value of any shape where the question is of a `Json`.
    played(
        r#"
use roles { owner }
main() -> Json { ask owner -> v: Json { label: "What?" }  return v }
test "t" { run main() as owner  answer v with provide { edits: ["shorter", 2] }  expect result.at("edits.2")?.int == 2 }
"#,
    );
    refused(
        "use roles { owner }\nlet cards: List<Text> = [\"a\"]\nmain() -> Int { return cards.len }",
        "`fn cards() -> List<Text> = ...`, read as `cards()`",
    );
    refused(
        r#"use roles { owner }
api s { url: "https://s.example"  tool send(n: Int) -> Text post "/m" body { m: 1 } "Sends." }
main() -> Text { call send(n: 1) -> r: Text  return r }"#,
        "`n` goes nowhere: neither the path nor the body names it",
    );
    refused(
        r#"use roles { owner }
agent a { provider: openai  model: "small"  key: k }
main() -> Text {
  ask owner -> k: Text { label: "The key?" }
  task t -> r: Text { by: a  goal: "Say hello"  ensure r != "" }
  return r
}"#,
        "names a variable of the environment",
    );
    refused(
        "tenant Shop { name: Text = \"x\" }\nquota { weight tenant.share }\nmain() { return 1 }",
        "reads a whole number of the tenant's profile",
    );
    accepted(
        "tenant Shop { share: Int = 1 }\nquota { concurrent 5  weight tenant.share }\nmain() -> Int { return 1 }",
    );
}

/// `expect waiting` above a `later` is of a run that waits for it: not of one
/// that had ended before.
#[test]
fn waiting_is_said_of_a_run_that_had_not_ended() {
    let src = r#"use roles { owner }
workflow one() -> Text {
  wait 2d
  return "over"
}
test "over long before" { run one() as owner  later 27d  expect waiting  later 1d }
test "over, and said below" { run one() as owner  later 27d  expect waiting  later 1d  expect result == "over" }
test "it waits" { run one() as owner  later 1d  expect waiting  later 1d  expect done }
"#;
    let ran = leash::Program::parse(src).unwrap().test();
    for r in &ran[..2] {
        let said = r.failures.join("\n");
        assert!(
            said.contains("expected waiting, the run is done: it had ended before"),
            "{}: {said}",
            r.name
        );
    }
    assert!(ran[2].failures.is_empty(), "{:?}", ran[2].failures);
}

/// With a `seed` a draw is no chance at all: the same for the same seed, in
/// every run, in a test and out of it.
#[test]
fn a_draw_with_a_seed_is_the_same_each_time() {
    let p = Program::parse(
        r#"
main(who: Text = "ana", n: Int = 7) -> Text {
  let a = random(1, 100, seed: who)
  let b = random(1, 100, seed: who)
  let c = random(1, 100, seed: "ben")
  let d = random(["red", "green", "blue"], seed: "{who}/colour")
  let e = random(seed: n, 1, 1000000)
  return "{a} {b} {c} {d} {e}"
}
test "one" { run main()  expect result == "83 83 97 blue 181592" }
test "it can still be given" {
  given a = 5
  given d = "green"
  run main()
  expect result.starts_with("5 83")
  expect result.contains("green")
}
"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let wf = |line: &str| format!("main(m: Text? = none) {{\n  {line}\n  say \"{{n}}\"\n}}\n");
    refused(
        &wf("let n = random(1, 6, seed: m)"),
        "the `seed` of `random`, an Int or a Text,",
    );
    refused(
        &wf("let n = random(1, 6, seed: 1.5)"),
        "the `seed` of `random`",
    );
    refused(
        &wf("let n = random(seed: \"x\")"),
        "`random` draws one whole number",
    );
    refused(&wf("let n = in_turn([1], seed: \"x\")"), "");
}
