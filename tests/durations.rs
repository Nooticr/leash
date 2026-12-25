//! A length of time as a value: `90s`, `1h30m`, an input that is a
//! `Duration`, and every setting that takes one.

use leash::Program;

const HEAD: &str = "use roles { owner }\n";
const API: &str = "api a { url: \"https://x.example\" tool t() -> Int reads get \"/x\" \"X.\" }\n";

fn passes(src: &str) {
    let p = Program::parse(&format!("{HEAD}{src}")).unwrap_or_else(|e| panic!("{e:#?}\n{src}"));
    let all = p.test();
    assert!(!all.is_empty(), "no test in {src}");
    for r in all {
        assert!(
            r.failures.is_empty(),
            "{}: {:#?}\n{src}",
            r.name,
            r.failures
        );
    }
}

fn refused(src: &str, why: &[&str]) {
    let errs = Program::parse(&format!("{HEAD}{src}")).err();
    let errs = errs.unwrap_or_else(|| panic!("let through: {src}"));
    for w in why {
        assert!(
            errs.iter().any(|e| e.contains(w)),
            "{src}\nwants: {w}\ngot: {errs:#?}"
        );
    }
}

#[test]
fn a_duration_is_worked_with_as_a_value() {
    passes(
        r#"
main(a: Duration, b: Duration) -> Text {
  return "{a == b} {a < b} {a.min(b)} {(a - b).abs} {a.in_ms} {a * 1.5} {2 * a} {a / b} {a / 4} {a + b - 1s} {-a} {a.to_iso} {a.in_units}"
}
test "the same, written two ways" {
  run main(a: 1h, b: 60m) as owner
  expect result == "true false 1h 0s 3600000 1h30m 2h 1 15m 1h59m59s -1h PT1H 1h"
}
test "one shorter" {
  run main(a: 90s, b: 2m) as owner
  expect result == "false true 90s 30s 90000 2m15s 3m 0.75 22s500ms 3m29s -1m30s PT1M30S 1m30s"
}
"#,
    );
}

#[test]
fn a_list_of_them_goes_by_how_long_each_is() {
    passes(
        r#"
main(xs: List<Duration>) -> Text {
  let most = xs.max ?? 0s
  let mean = xs.average ?? 0s
  return "{xs.sum} {xs.sort} {most} {mean} {xs.unique} {xs.contains(1m)} {xs.minus([60s])} {xs.union([2h])} {xs.sort_by(x => x.in_ms).len}"
}
test "four" {
  run main(xs: [90s, 60s, 1m, 2h]) as owner
  expect result == "2h3m30s [\"60s\",\"1m\",\"90s\",\"2h\"] 2h 30m52s500ms [\"90s\",\"60s\",\"2h\"] true [\"90s\",\"2h\"] [\"90s\",\"60s\",\"2h\"] 4"
}
test "none" {
  run main(xs: []) as owner
  expect result == "0s [] 0s 0s [] false [] [\"2h\"] 0"
}
"#,
    );
}

#[test]
fn days_and_moments_are_moved_by_one() {
    passes(
        r#"
main(at: Text, by: Duration) -> Text {
  let then = at.later_by(by)
  return "{then} {at.time_until(then)} {then.time_until(at) == -by}"
}
test "a moment" {
  run main(at: "2027-01-01T23:30:00Z", by: 1h30m) as owner
  expect result == "2027-01-02T01:00:00Z 1h30m true"
}
test "a day" {
  run main(at: "2027-01-31", by: 2d) as owner
  expect result == "2027-02-02 2d true"
}
test "a day is not moved by hours" {
  run main(at: "2027-01-31", by: 2h) as owner
  expect failed "moves a day by whole days"
}
"#,
    );
}

#[test]
fn a_text_that_writes_one_is_read() {
    passes(
        r#"
type Plan { pause: Duration  slack: Duration? }
main(text: Text, plan: Plan) -> Text {
  let read = text.to_duration ?? plan.slack ?? 5s
  return "{read.in_seconds} {plan.pause}"
}
test "as this language writes it" {
  run main(text: "1m30s", plan: Plan { pause: 7m, slack: none }) as owner
  expect result == "90 7m"
}
test "as ISO 8601 does" {
  run main(text: "PT1H", plan: Plan { pause: 7m, slack: none }) as owner
  expect result == "3600 7m"
}
test "in no way" {
  run main(text: "soon", plan: Plan { pause: 7m, slack: 1m }) as owner
  expect result == "60 7m"
}
"#,
    );
}

#[test]
fn every_step_that_waits_takes_one() {
    passes(&format!(
        "{API}{}",
        r#"
main(patience: Duration, n: Int) -> Text {
  wait patience
  wait patience * 2 + 30s
  wait n * 1m + 30s
  wait 1m30s
  try within patience { call t() -> x: Int { within: patience } } on fail { skip }
  return "done"
}
test "the clock goes by it" {
  tool t returns 1
  run main(patience: 1m, n: 2) as owner
  later 1m
  later 2m30s
  later 2m30s
  later 90s
  expect result == "done"
}
"#
    ));
}

/// How long each pause is shows in how many tries begin in a given time.
#[test]
fn the_pauses_between_tries_are_worked_out() {
    for (policy, tries) in [
        // Two seconds each: at 0, 2, 4, 6, 8 and 10.
        ("retry for 10s backoff n * 1s by 1", 6),
        ("retry for n * 5s backoff 2s by 1", 6),
        ("retry for n * 5s backoff 2s", 3),
        // At 0, 1, 3, 6, 9 and 12.
        ("retry for 12s backoff 1s up to pause", 6),
        // At 0, 1, 5 and 12.
        ("retry for 12s backoff 1s plus pause", 4),
        // Each of 1s and 3s more.
        (
            "retry for 12s backoff 1s by 1 jitter pause to n * 1s + 1s",
            4,
        ),
        ("retry for 12s wait pause", 5),
        ("retry for pause * 4 wait pause", 5),
        // What a service said of itself is a text, and has a length too.
        ("retry for 12s wait failure_status.len * 1s", 5),
    ] {
        passes(&format!(
            r#"
api a {{ url: "https://x.example" tool t() -> Text once post "/x" "X." }}
main(n: Int, pause: Duration) -> Text {{
  got = try {{
    call t() -> x: Text
    yield x
  }} on fail transient, quota, unavailable {{ {policy} }} on fail {{ skip }}
  return "{{work(got).attempts}}"
}}
test "it" {{
  tool t fails "503 busy"
  run main(n: 2, pause: 3s) as owner
  expect result == "{tries}"
}}
"#
        ));
    }
}

#[test]
fn a_time_that_several_share_is_written_once() {
    let src = |f: &str, set: &str| {
        format!("{f}\napi a {{ url: \"https://x.example\" {set} tool t() -> Int reads get \"/x\" \"X.\" }}\nmain() -> Int {{ call t() -> n: Int\n return n }}\n")
    };
    let f = "fn patience() -> Duration { 90s }";
    for set in [
        "timeout: patience()",
        "quiet: patience()",
        "rest: patience() after 3 failures",
    ] {
        let p = Program::parse(&format!("{HEAD}{}", src(f, set)));
        assert!(p.is_ok(), "{set}: {:#?}", p.err());
    }
    refused(
        &src(f, "timeout: patiense()"),
        &["no `fn patiense`", "patience"],
    );
    refused(
        &src(
            "fn patience(n: Int) -> Duration { n * 1s }",
            "timeout: patience()",
        ),
        &["a setting is read before any run"],
    );
    refused(
        &src("fn patience() -> Duration { 100ms }", "quiet: patience()"),
        &["`quiet` takes 1s to 1d"],
    );
    refused(&src(f, "timeout: patience"), &["`patience()`"]);
    refused(&src(f, "timeout: 5"), &["10ms or more"]);
}

#[test]
fn what_is_no_duration_is_refused() {
    for (src, why) in [
        (
            "main(day: Text) -> Text { return day + 30d }",
            "`day.later_by(2d)`",
        ),
        ("main(n: Int) -> Duration { return n + 1s }", "(n + 1) * 1s"),
        (
            "main(n: Int) -> Int { wait n\n return n }",
            "`n * 1s` is that many seconds",
        ),
        (
            "main(n: Int) -> Int { wait n + 1\n return n }",
            "`(n + 1) * 1s` is that many seconds",
        ),
        (
            "main(n: Int) -> Int { wait n + 2 * 1m\n return n }",
            "a time goes with another time",
        ),
        (
            "main(day: Text) -> Int { wait day\n return 1 }",
            "`wait until day`",
        ),
        (
            "main(d: Duration?) -> Int { wait d\n return 1 }",
            "`d ?? 5m`",
        ),
        ("main(d: Duration) -> Text { return d }", "`\"{time}\"`"),
        ("main(d: Duration) -> Int { return d }", "`time.in_seconds`"),
        (
            "main(d: Text) -> Duration { return d }",
            "`text.to_duration`",
        ),
        ("main(d: Int) -> Duration { return d }", "`n * 1s` has"),
        (
            "main(d: Duration) -> Bool { return d == \"1h\" }",
            "they are never equal",
        ),
        (
            "main(d: Duration) -> Duration { return d * d }",
            "multiplied by a number",
        ),
        (
            "main(d: Duration) -> Int { return d.len }",
            "a Duration has no `.len`",
        ),
        (
            "main(d: Duration = 90) -> Text { return \"{d}\" }",
            "a number has no unit",
        ),
        ("main() -> Duration { return 30m1h }", "larger units first"),
        ("main() -> Duration { return 1h1h }", "each once"),
    ] {
        refused(src, &[why]);
    }
}

#[test]
fn a_program_may_have_a_type_of_that_name() {
    passes(
        r#"
type Duration = "short" | "long"
main(d: Duration) -> Duration { return if d == "short" { "long" } else { "short" } }
test "its own" { run main(d: "short") as owner  expect result == "long" }
"#,
    );
}

#[test]
fn a_duration_says_when_an_item_is_due_and_how_long_steps_may_take() {
    passes(
        r#"use roles { owner }
signal paid: Text
lock prices
type Job { id: Text }
queue jobs: Job by id
workflow main(d: Duration = 1h30m, hours: Int = 3) -> Text {
  add jobs Job { id: "1" } expires in d * 2
  add jobs Job { id: "2" } due in d
  add jobs Job { id: "3" } expires d
  add jobs Job { id: "4" } expires in hours / 2 * 1h
  emit paid("x") { expires: d }
  x = try within d { wait 3h  yield "a" } on fail { skip }
  y = try within d * 2 { wait 7h  yield "a" } on fail { skip }
  hold prices within d { say "held" }
  let f = jobs.figures()
  return "{work(x).failed ?? "-"}, {work(y).failed ?? "-"}, {f.open} open"
}
test "late" {
  run main() as owner
  later 2d
  expect result == "it was not done within 1h30m, it was not done within 3h, 1 open"
}
"#,
    );
    for (step, why) in [
        (
            "add jobs Job { id: t } due d",
            "so long from now is `due in d`",
        ),
        (
            "hold prices within gone { say \"x\" }",
            "`gone` is read before anything produces it",
        ),
        (
            "try within t { say \"x\" } on fail { skip }",
            "how long its steps may take is a text",
        ),
    ] {
        let src = format!("lock prices\ntype Job {{ id: Text }}\nqueue jobs: Job by id\nworkflow main(d: Duration, t: Text) -> Int {{\n  {step}\n  return 1\n}}\n");
        refused(&src, &[why]);
    }
}

#[test]
fn a_note_of_one_is_added_to() {
    passes(
        r#"
notes tally { waited: Duration = 0s }
main(d: Duration = 90s) -> Text {
  note tally.waited += d * 3
  note tally.waited -= 30s
  note tally.waited += -d
  return "{tally.waited} {-d} {(-d).abs()}"
}
test "sums" { run main() as owner  expect result == "2m30s -1m30s 1m30s" }
"#,
    );
}
