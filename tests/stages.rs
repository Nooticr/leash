//! `text = stages at most 6 { draft(notes: Text = "") { ... go to
//! review(text: text) }  review(text: Text) { ... } }`: steps that have a
//! name, and a run that goes from one to another, forwards or back.

use leash::inbox::{FileInbox, Inbox, Signal};
use leash::{Engine, Program};
use serde_json::json;
use std::path::PathBuf;

const HEAD: &str = r#"
use roles { owner, finance }

agent writer { provider: anthropic  model: "claude-haiku-5-5" }
type Verdict { good: Bool, why: Text }
signal paid: Text
tools bank { url: "http://127.0.0.1:9"  tool pay(to: Text) -> Text once "Pays" }
"#;

const ESSAY: &str = r#"
workflow essay(topic: Text) -> Text {
  text = stages at most 6 {
    draft(notes: Text = "") {
      task write -> text: Text {
        by: writer
        goal: "Write about {topic}. {notes}"
        ensure text.len > 0 else "it says something"
      }
      go to review(text: text)
    }
    review(text: Text) {
      task judge -> v: Verdict {
        by: writer
        goal: "Is this good? {text}"
        ensure v.why.len > 0 else "it says why"
      }
      if !v.good { go to draft(notes: v.why) }
      go to ship(text: text)
    }
    ship(text: Text) { yield "{text}, after {round}" }
  }
  return text
}
"#;

const ORDER: &str = r#"
workflow order(id: Text) -> Text {
  state = stages {
    asked {
      ask finance -> ok: Bool { label: "Do we take this order?"  show: id }
      if ok { go to waiting }
      go to refused(why: "finance said no")
    }
    waiting(tries: Int = 1) {
      wait for signal paid where p == id timeout 1d -> p
      if p != none { go to done }
      if tries >= 3 { go to refused(why: "never paid") }
      say "Reminder {tries} for {id}"
      go to waiting(tries: tries + 1)
    }
    refused(why: Text) { yield "refused: {why}" }
    done { yield "paid" }
  }
  return state
}
"#;

fn with(src: &str) -> String {
    format!("{HEAD}{src}")
}

fn plays(src: &str) {
    let src = with(src);
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")));
    let reports = p.test();
    assert!(!reports.is_empty());
    for r in reports {
        let why = r.failures.join("\n");
        assert!(r.failures.is_empty(), "test \"{}\":\n{why}\n{src}", r.name);
    }
}

fn refused(src: &str, why: &str) {
    let src = with(src);
    match Program::parse(&src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}\n{src}",
            errs.join("\n")
        ),
    }
}

#[test]
fn a_run_goes_from_a_stage_to_the_one_it_names() {
    let tests = r#"
test "straight through" {
  task write returns "a"
  task judge returns Verdict { good: true, why: "fine" }
  run essay(topic: "mugs") as owner
  expect result == "a, after 3"
}
test "back once" {
  task write returns "a{round}"
  task judge returns Verdict { good: round > 2, why: "too short" }
  run essay(topic: "mugs") as owner
  expect result == "a3, after 5"
}
test "never good enough" {
  task write returns "a"
  task judge returns Verdict { good: false, why: "too short" }
  run essay(topic: "mugs") as owner
  expect failed "went through 6, `at most 6`, and `review` goes on to `draft`"
}
"#;
    plays(&format!("{ESSAY}{tests}"));
}

#[test]
fn states_of_an_order_wait_and_are_come_back_to() {
    let tests = r#"
test "paid after a reminder" {
  run order(id: "o1") as owner
  answer ok with provide true
  later 1d
  signal paid("o1")
  expect result == "paid"
  expect said "Reminder 1 for o1"
}
test "never paid" {
  run order(id: "o1") as owner
  answer ok with provide true
  later 4d
  expect result == "refused: never paid"
}
test "no" {
  run order(id: "o1") as owner
  answer ok with provide false
  expect result == "refused: finance said no"
}
"#;
    plays(&format!("{ORDER}{tests}"));
}

#[test]
fn it_stands_in_the_other_blocks_and_holds_them() {
    plays(
        r#"
workflow side() -> Text {
  let got = for k in ["a", "b", "c"] parallel 3 {
    r = stages { p { go to q(n: 1) }  q(n: Int) { if n < 3 { go to q(n: n + 1) } yield "{k}{n}{round}" } }
    yield r
  }
  return got.join(" ")
}
workflow inner() -> Text {
  x = stages {
    a { y = stages { p { go to q }  q { yield "in {round}" } }  go to b(t: "{y}, {round}") }
    b(t: Text) { yield t }
  }
  return x
}
workflow early() -> Text {
  stages { a { go to b }  b { return "early {round}" } }
}
workflow second() -> Text {
  x = stages from b(t: "k") at most 3 { a { yield "a" }  b(t: Text) { if t == "z" { go to a } yield t } }
  return x
}
workflow undone() -> Text {
  stages {
    a { say "a" undo { say "not a" }  go to b }
    b { say "b" undo { say "not b" }  fail "no" }
  }
}
workflow narrowed(t: Text?) -> Text {
  x = stages {
    a(u: Text? = t) { if u == none { go to b(t: "nothing") }  go to b(t: u) }
    b(t: Text) { yield t }
  }
  return "{t ?? "-"} {x}"
}
lock till
workflow held() -> Text {
  x = stages { a { hold till { go to b } }  b { yield "b" } }
  return x
}
workflow life(n: Int = 0) -> Text {
  stages { a { go to b }  b { if n > 2 { return "over {n}" }  begin again(n: n + 1) } }
}
test "side by side" { run side() as owner  expect result == "a34 b34 c34" }
test "one in another" { run inner() as owner  expect result == "in 2, 1" }
test "a return leaves it all" { run early() as owner  expect result == "early 2" }
test "from another than the first" { run second() as owner  expect result == "k" }
test "what each did is undone" {
  run undone() as owner
  expect failed "no"
  expect said "not a"
  expect said "not b"
}
test "an input hides a name, and no longer after" {
  run narrowed(t: none) as owner
  expect result == "- nothing"
}
test "a lock is let go" { run held() as owner  expect result == "b" }
test "a run that never ends" { run life() as owner  expect begun life }
"#,
    );
    plays(
        r#"
policy { limit rounds 4 }
workflow long() -> Text {
  x = stages { a(n: Int = 1) { if n < 9 { go to a(n: n + 1) }  yield "e" } }
  return x
}
test "what the policy says of loops holds for it" { run long() as owner  expect failed "went through 4" }
"#,
    );
}

#[test]
fn what_makes_no_sense_is_refused() {
    let one = |body: &str| format!("workflow w() -> Text {{ {body}  return \"a\" }}");
    let no = |body: &str, why: &str| refused(&one(body), why);
    no("go to x", "stands outside any `stages`");
    // A `yield` leaves nothing: the stage went on, and its value was lost.
    no(
        "r = stages { a { if true { yield \"early\" }  go to b } b { yield \"late\" } }",
        "what this `yield` hands out is lost",
    );
    no(
        "r = stages { a { yield \"early\"  if true { go to b } else { go to b } } b { yield \"late\" } }",
        "stage `a` goes on with a `go to` after it",
    );
    no(
        "stages { a { go to bb } b { go to b } }",
        "did you mean `b`?",
    );
    no(
        "stages { a { go to b } b(t: Text) { say t } }",
        "`go to b` does not give `t`",
    );
    no(
        "stages { a { go to b(tt: \"x\") } b(t: Text) { say t } }",
        "`tt`, which is no input",
    );
    no(
        "stages { a { go to b(t: 3) } b(t: Text) { say t } }",
        "`t`, given to `go to b`, is an Int",
    );
    no(
        "stages { a(t: Text = 3) { say t } }",
        "`t`, an input of stage `a`, is an Int",
    );
    no(
        "stages { a { say \"x\" } b { say \"y\" } }",
        "no stage goes to `b`",
    );
    no(
        "stages { a { go to a } a { say \"x\" } }",
        "have two named `a`",
    );
    no(
        "stages { a { go to b  say \"x\" } b { say \"y\" } }",
        "`go to` ends the stage",
    );
    no(
        "stages { a { for x in [1, 2] { go to b } } b { say \"y\" } }",
        "inside a block that is played for itself",
    );
    no(
        "stages { a { let t = \"x\"  go to b } b { say t } }",
        "stays there",
    );
    no(
        "stages { a { let t = \"x\"  say t } }  say t",
        "stays there",
    );
    no(
        "stages { a(t: Text) { say t } }",
        "`stages from a(t: ...) { ... }`",
    );
    no(
        "for i in [1] { stages { a { break } } }",
        "`break` inside a stage",
    );
    no(
        "stages at most 0 { a { say \"x\" } }",
        "at least 1 is played",
    );
    no(
        "stages at most \"3\" { a { say \"x\" } }",
        "`at most \"3\"` is a Text",
    );
    no("stages { a { go to b } b { go to a } }", "none is the last");
    no("stages { a { yield \"x\" } }", "give the whole a name");
    no("x = stages { a { say \"x\" } }", "never yields");
    no(
        "x = stages { a { if 1 == 1 { go to b } } b { yield \"y\" } }",
        "stage `a` can come to its end without a `yield`",
    );
    no(
        "x = stages { a { go to b } b { yield 1 } c { yield \"y\" } }",
        "no stage goes to `c`",
    );
    no(
        "stages { a { stages { p { go to b } } } b { say \"x\" } }",
        "one of the `stages` around these",
    );
    no(
        "stages from a(w: writer) { a(w: Agent) { say \"x\" } }",
        "holds an agent",
    );
    no(
        "let round = 3  stages { a { say \"{round}\" } }",
        "`round` is already a name",
    );
    no("stages { }", "with none in it");
    no("goto a", "with `go to`, inside `stages`");
    no("state a { say \"x\" }", "there is no `state`");
    no("x = stages a { a { yield \"x\" } }", "after `stages` stand");
    no("return stages { a { yield \"x\" } }", "has a name first");
    no(
        "stages from a(t: \"x\") { a(t: Text untrusted) { say t } }",
        "as trusted as what",
    );
}

/// A stage a run comes back to is given what each `go to` gives: it is as
/// trusted as the least of it, and so is what the last one yields.
#[test]
fn a_stranger_s_text_keeps_its_mark_from_stage_to_stage() {
    let w = |body: &str| format!("workflow w(note: Text untrusted) -> Text {{ {body} }}");
    let why = "untrusted text: the input `note` of `w`";
    refused(
        &w("x = stages { a { go to b(to: \"ana\") } b(to: Text) { call pay(to: to) -> r: Text  if r == \"again\" { go to b(to: note) }  yield r } }  return x"),
        why,
    );
    refused(
        &w("x = stages { a(t: Text = \"\") { if t != \"\" { call pay(to: t) -> r: Text  yield r } else { go to b(t: note) } } b(t: Text) { go to c(t: t) } c(t: Text) { go to a(t: t) } }  return x"),
        why,
    );
    refused(
        &w("x = stages { a { go to b(t: note) } b(t: Text) { yield t } }  call pay(to: x) -> r: Text  return r"),
        why,
    );
    let src = with(&w("x = stages { a { go to b(to: \"ana\", n: note) } b(to: Text, n: Text) { call pay(to: to) -> r: Text  yield \"{r}{n}\" } }  return x"));
    Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("leash-stages-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A run that stops in a stage goes on in it from its journal, and what was
/// done is not done again.
#[test]
fn it_goes_on_from_its_journal() {
    let dir = folder("resume");
    let journal = dir.join("run.jsonl").to_str().unwrap().to_string();
    let src = r#"
workflow w(id: Text) -> Text {
  x = stages {
    a { say "began"  let k = uuid()  go to b(k: k) }
    b(k: Text, n: Int = 1) {
      wait for signal paid where p == id timeout 9d -> p
      say "heard {n}"
      if n < 2 { go to b(k: k, n: n + 1) }
      yield "{k.len} {n} {round}"
    }
  }
  return x
}
"#;
    let p = Program::parse(&with(src)).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let run = || {
        Engine::live(&p)
            .journal(&journal)
            .run(None, &json!({"id": "o1"}), &json!({}), "owner")
    };
    let kinds = || {
        let text = std::fs::read_to_string(&journal).unwrap();
        let all = text
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap());
        all.map(|e| e["kind"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let tell = |n: usize| {
        let s = json!({"id": format!("paid-{n}"), "signal": "paid", "value": "o1", "by": "owner", "n": n,
            "at": leash::inbox::now_ms()});
        FileInbox::beside(&journal).put(&Signal::from_json(&s).unwrap())
    };
    let _ = run();
    assert_eq!(kinds().last().unwrap(), "signal.waiting");
    tell(1).unwrap();
    let _ = run();
    assert_eq!(kinds().last().unwrap(), "signal.waiting");
    let _ = run();
    tell(2).unwrap();
    let _ = run();
    let all = kinds();
    let count = |k: &str| all.iter().filter(|x| *x == k).count();
    assert_eq!(all.last().unwrap(), "run.done", "{all:?}");
    assert_eq!(
        (count("stage.begun"), count("stages.over"), count("said")),
        (3, 1, 3),
        "{all:?}"
    );
    let last = std::fs::read_to_string(&journal).unwrap();
    assert!(last.contains(r#""output":"36 2 3""#), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_test_says_which_stages_were_never_played() {
    let tests = r#"
test "no" {
  run order(id: "o1") as owner
  answer ok with provide false
  expect result == "refused: finance said no"
}
"#;
    let p = Program::parse(&with(&format!("{ORDER}{tests}"))).unwrap();
    let said = leash::coverage::text(&p.coverage(&p.test()));
    for stage in ["waiting", "done"] {
        let line = format!("stage `{stage}`: the run never went there");
        assert!(said.contains(&line), "{line}\n{said}");
    }
    assert!(!said.contains("stage `refused`"), "{said}");
}

/// An answer that is never asked for: `round` counts the stages, not the
/// times one of them is played.
#[test]
fn a_test_is_told_what_round_counts_here() {
    let src = r#"
use roles { owner }
agent writer { provider: anthropic  model: "claude-haiku-5-5" }
workflow draft() -> Text {
  text = stages {
    write { task words -> t: Text { by: writer  goal: "write"  ensure t.words <= 200 }  if round < 3 { go to check }  yield t }
    check { go to write }
  }
  return text
}
test "x" {
  run draft() as owner
  task words returns "one" then returns "two"
  expect result == "one"
}
"#;
    let said = Program::parse(src).unwrap().test()[0].failures.join("\n");
    assert!(
        said.contains("`round` counts the stages begun") && said.contains("when round == 3"),
        "{said}"
    );
}

/// A `match` in every arm of which the run goes on, or gives the value, does
/// not come to its end.
#[test]
fn a_match_goes_on_in_each_of_its_arms() {
    let src = r#"
enum Way { Left  Right(n: Int)  Gone }
workflow ways(w: Way, c: Text = "1") -> Text {
  ended = stages {
    menu { match w { Left => { match c { "1" => { go to a }  _ => { go to b(n: 0) } } }  Right(n) => { go to b(n: n) }  Gone => { yield "none" } } }
    a { yield "a" }
    b(n: Int) { yield "b{n}" }
  }
  return ended
}
workflow each(ws: List<Way>) -> Text {
  all = for w in ws { match w { Left => { yield 1 }  Right(n) => { yield n }  Gone => { yield 0 } } }
  return "{all}"
}
test "a" { run ways(w: Left)  expect result == "a" }
test "b" { run ways(w: Left, c: "2")  expect result == "b0" }
test "c" { run ways(w: Right(3))  expect result == "b3" }
test "d" { run ways(w: Gone)  expect result == "none" }
test "e" { run each(ws: [Left, Right(3)])  expect result == "[1,3]" }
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
    let less = src.replace(
        "Right(n) => { go to b(n: n) }",
        "Right(n) => { say \"{n}\" }",
    );
    let why = leash::Program::parse(&less)
        .err()
        .unwrap_or_default()
        .join("\n");
    assert!(
        why.contains("stage `menu` can come to its end without a `yield`"),
        "{why}"
    );
}
