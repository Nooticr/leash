//! `try within 10m { … }` and `run … { within: 10m … }`: several steps that
//! have a time together. What is over is stopped, a call that acts too, what
//! was done is put right, and the failure says how long there was.

use leash::Program;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    let said = match Program::parse(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => e.join("\n"),
    };
    assert!(
        said.contains(why),
        "refused, but not for `{why}`:\n{said}\n{src}"
    );
}

fn passes(src: &str) {
    for r in accepted(src).test() {
        let said = r.failures.join("\n");
        assert!(said.is_empty(), "test \"{}\":\n{said}", r.name);
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-limits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const SHOP: &str = r#"
use roles { owner }
agent clerk { provider: http url: "http://a.invalid" }
tools shop { url: SHOP_URL
  tool book(x: Text) -> Text once "Books it"
  tool unbook(x: Text) -> Text once "Lets go of it"
}
signal paid: Text
"#;

#[test]
fn several_steps_have_a_time_together() {
    passes(&format!(
        r#"{SHOP}
workflow trip(who: Text) -> Text {{
  x = try within 10m {{
    call book(x: who) -> b: Text
    undo {{ call unbook(x: b) -> u: Text }}
    task say -> line: Text {{ by: clerk  goal: "Tell {{who}}"  ensure line.len > 0 }}
    yield line
  }} on fail {{ skip }}
  if x == none {{ return "{{work(x).failed ?? ""}}, {{work(x).failure?.kind ?? "other"}}" }}
  return x
}}
test "in time" {{
  tool book returns "b1"
  task say takes 9m returns "booked"
  later 9m
  run trip(who: "Ana") as owner
  expect result == "booked"
  expect !called unbook
}}
test "late: what was done is put right" {{
  tool book returns "b1"
  tool unbook returns "ok"
  task say takes 11m returns "booked"
  later 10m
  run trip(who: "Ana") as owner
  expect result == "it was not done within 10m, transient"
  expect called unbook 1 times
}}
test "a call that acts is given up too" {{
  tool book takes 20m returns "b1"
  later 10m
  later 1m
  run trip(who: "Ana") as owner
  expect result == "it was not done within 10m, transient"
  expect !called unbook
}}
"#
    ));
}

#[test]
fn each_try_has_the_time_anew() {
    passes(&format!(
        r#"{SHOP}
workflow twice() -> Text {{
  x = try within 5m {{
    task say -> line: Text {{ by: clerk  goal: "Say it"  ensure line.len > 0 }}
    yield line
  }} on fail transient {{ retry 1 }} on fail {{ skip }}
  return x ?? "none after {{work(x).attempts}}"
}}
test "the second is in time" {{
  task say takes 6m returns "slow" then takes 4m returns "quick"
  later 5m
  later 4m
  run twice() as owner
  expect result == "quick"
}}
test "neither is" {{
  task say takes 6m returns "slow"
  later 5m
  later 5m
  run twice() as owner
  expect result == "none after 2"
}}
"#
    ));
}

#[test]
fn a_run_a_question_and_a_signal_are_held_to_it() {
    passes(&format!(
        r#"{SHOP}
workflow part() -> Text {{
  task say -> line: Text {{ by: clerk  goal: "Say it"  ensure line.len > 0 }}
  return line
}}
workflow whole(n: Int) -> Text {{
  run part() -> r {{ within: n * 1m  on fail {{ skip }} }}
  return r ?? "none"
}}
workflow asks() -> Text {{
  try within 2d {{
    ask owner -> ok: Text {{ label: "Fine?" }}
    return ok
  }} on fail {{ abort }}
}}
workflow hears(n: Int) -> Text {{
  x = try within n * 1h {{
    wait for signal paid timeout 9d -> how
    yield how ?? "never"
  }} on fail {{ skip }}
  return x ?? work(x).failed ?? "?"
}}
workflow each_one(all: List<Int>) -> List<Text> {{
  out = for n in all {{
    one = try within n * 1m {{ run part() -> r  yield r }} on fail {{ skip }}
    yield one ?? "late"
  }}
  return out
}}
test "a run in time" {{ task say takes 5m returns "q"  later 5m  run whole(n: 6) as owner  expect result == "q" }}
test "a run too late" {{ task say takes 5m returns "q"  later 5m  run whole(n: 2) as owner  expect result == "none" }}
test "a question answered" {{ answer ok with provide "yes"  run asks() as owner  expect result == "yes" }}
test "a question nobody answers" {{ later 3d  run asks() as owner  expect failed "it was not done within 2d" }}
test "a signal that comes" {{ later 1h  signal paid("card")  run hears(n: 3) as owner  expect result == "card" }}
test "a signal that does not" {{ later 4h  run hears(n: 3) as owner  expect result == "it was not done within 3 * 1h" }}
test "each round has its own" {{
  task say takes 3m returns "q"
  later 1m
  later 3m
  later 2m
  run each_one(all: [1, 5, 2]) as owner
  expect result == ["late", "q", "late"]
}}
"#
    ));
}

#[test]
fn one_within_another_has_no_more_than_is_left() {
    passes(&format!(
        r#"{SHOP}
workflow nested() -> Text {{
  x = try within 10m {{
    task first -> a: Text {{ by: clerk  goal: "Say it"  ensure a.len > 0 }}
    y = try within 8m {{
      call book(x: a) -> b: Text
      yield b
    }} on fail {{ skip }}
    yield y ?? "inner"
  }} on fail {{ skip }}
  return x ?? work(x).failed ?? "?"
}}
test "the inner one ends first" {{
  task first returns "a1"
  tool book takes 9m returns "b"
  later 9m
  run nested() as owner
  expect result == "inner"
}}
test "the outer one does" {{
  task first takes 5m returns "a1"
  tool book takes 9m returns "b"
  later 5m
  later 6m
  run nested() as owner
  expect result == "it was not done within 10m"
}}
"#
    ));
}

#[test]
fn a_time_is_written_and_worked_out_as_any_other() {
    refused(
        "main() -> Text { x = try within { yield \"a\" } on fail { skip }  return x ?? \"-\" }",
        "`within` says how long the steps may take together",
    );
    refused(
        "main() -> Text { x = try within 0s { yield \"a\" } on fail { skip }  return x ?? \"-\" }",
        "10ms to 10 years",
    );
    refused(
        "workflow p() -> Text { return \"a\" }\nmain() -> Text { run p() -> r { within: 5m }  return r }",
        "say what is done when it fails",
    );
    // Worked out to nothing: it is no time.
    let p = accepted(
        "use roles { owner }\nmain(n: Int = 0) -> Text { x = try within n * 1m { yield \"a\" } on fail { skip }  return x ?? work(x).failed ?? \"-\" }\ntest \"none\" { run main() as owner  expect result == \"a\" }\ntest \"less\" { run main(n: -3) as owner  expect result == \"a\" }",
    );
    let said = p.test()[0].failures.join("\n");
    assert!(
        said.contains("`within n * 1m` comes to 0s, and steps are given 10ms or more"),
        "{said}"
    );
    let said = p.test()[1].failures.join("\n");
    assert!(
        said.contains("comes to less than no time (-3 times 1m)"),
        "{said}"
    );
}

#[test]
fn a_command_that_goes_on_too_long_is_stopped() {
    let dir = folder("sleep");
    let src = r#"
use roles { owner }
tools machine { allow: [python3] }
main() -> Text {
  x = try within 1s {
    call python3(args: ["-c", "import time; time.sleep(20)"]) -> done: Text
    yield "slept"
  } on fail { skip }
  return x ?? work(x).failed ?? "-"
}
"#;
    let p = accepted(src);
    let path = dir.join("r.jsonl").to_string_lossy().into_owned();
    let none = serde_json::json!({});
    let began = Instant::now();
    let engine = leash::Engine::live(&p).journal(&path);
    let out = engine.run(None, &none, &none, "owner").unwrap().outcome;
    assert!(
        matches!(&out, leash::Outcome::Done(v) if v == "it was not done within 1s"),
        "{out:?}"
    );
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "it was waited for"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A test may look at the very moment the time is over: what is out then is
/// given up, as it is a moment later.
#[test]
fn a_test_looks_at_the_moment_the_time_is_over() {
    for at in ["5s", "6s"] {
        passes(&format!(
            r#"{SHOP}
api desk {{ url: "https://desk.invalid"
  tool slow(s: Int) -> Text post "/slow" "Acts, slowly."
  tool looks(s: Int) -> Text get "/slow" "Looks, slowly."
}}
workflow part() -> Text {{ call slow(s: 1) -> said: Text  return said }}
workflow calls() -> Text {{
  out = try within 5s {{ call slow(s: 1) -> said: Text  yield said }} on fail {{ abort }}
  return out
}}
workflow reads() -> Text {{
  out = try within 5s {{ call looks(s: 1) -> said: Text  yield said }} on fail {{ abort }}
  return out
}}
workflow runs() -> Text {{
  out = try within 5s {{ run part() -> said  yield said }} on fail {{ abort }}
  return out
}}
workflow agent() -> Text {{
  out = try within 5s {{
    task t -> said: Text {{ by: clerk  tools: [slow]  goal: "Ask."  ensure said != "" }}
    yield said
  }} on fail {{ abort }}
  return out
}}
test "a call" {{ tool slow takes 10m returns "late"  later {at}  run calls() as owner  expect failed "it was not done within 5s" }}
test "a look" {{ tool looks takes 10m returns "late"  later {at}  run reads() as owner  expect failed "it was not done within 5s" }}
test "a run" {{ tool slow takes 10m returns "late"  later {at}  run runs() as owner  expect failed "it was not done within 5s" }}
test "an agent" {{
  task t calls slow(s: 1) then returns "x"
  tool slow takes 10m returns "late"
  later {at}
  run agent() as owner
  expect failed "it was not done within 5s"
  expect called slow 1 times
}}
"#
        ));
    }
}

/// A test of a run that is not done says what it waits for.
#[test]
fn a_run_that_waits_says_for_what() {
    let p = accepted(&format!(
        r#"{SHOP}
main() -> Text {{
  task say -> line: Text {{ by: clerk  goal: "Say it"  ensure line.len > 0 }}
  ask owner -> ok: Text {{ label: "Fine?" }}
  wait for signal paid timeout 3d -> how
  return "{{line}} {{ok}} {{how ?? "-"}}"
}}
test "one" {{ task say takes 5m returns "q"  run main() as owner  expect result == "q" }}
test "two" {{ task say returns "q"  run main() as owner  expect done }}
test "three" {{ task say returns "q"  answer ok with provide "yes"  later 1h  run main() as owner  expect done }}
"#
    ));
    let why = [
        "the answer of `say` takes 5m: a `later 5m` in the test lets that go by",
        "waiting on `ok`: Fine?",
        "waiting for the signal `paid`",
    ];
    for (r, why) in p.test().iter().zip(why) {
        let said = r.failures.join("\n");
        assert!(said.contains(why), "test \"{}\":\n{said}", r.name);
    }
}

/// What a test says of a task in turn goes on from one go of a `try` to the
/// next, as what it says of a tool does.
#[test]
fn a_line_of_a_test_goes_on_with_the_next_try() {
    passes(&format!(
        r#"{SHOP}
workflow part(who: Text) -> Text {{
  task say -> line: Text {{ by: clerk  goal: "Greet {{who}}"  ensure line.len > 0  on fail {{ notify owner  abort }} }}
  return line
}}
workflow twice() -> Text {{
  x = try {{
    task look -> a: Text {{ by: clerk  goal: "Look"  ensure a.len > 0  on fail {{ notify owner  abort }} }}
    run part(who: a) -> r
    yield "{{a}} {{r}}"
  }} on fail {{ retry 2  skip }}
  return x ?? "none"
}}
workflow each_one() -> List<Text> {{
  out = for who in ["Ana", "Bo"] {{
    one = try {{ run part(who: who) -> r  yield r }} on fail {{ retry 1  skip }}
    yield one ?? "none"
  }}
  return out
}}
test "the workflow it runs" {{
  task look returns "a1"
  task say fails "HTTP 503: busy" then returns "hello"
  run twice() as owner
  expect result == "a1 hello"
}}
test "both of them" {{
  task look fails "HTTP 503: busy" then returns "a2" then returns "a3"
  task say fails "HTTP 503: busy" then returns "hello"
  run twice() as owner
  expect result == "a3 hello"
}}
test "each item begins the line" {{
  task say fails "HTTP 503: busy" then returns "hello"
  run each_one() as owner
  expect result == ["hello", "hello"]
}}
"#
    ));
}
