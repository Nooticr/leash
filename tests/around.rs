//! `around call when step.name != "clock.now" { ... proceed ... }`: steps
//! of the program before and after each step of a kind, written once.

use leash::{Engine, Program};
use serde_json::json;

const HEAD: &str = r#"
use roles { owner }

signal paid: Int
type Item { name: Text, price: Int }
tools shop {
  url: "http://127.0.0.1:9"
  tool add(item: Text, n: Int) -> Item once "Adds"
  tool look(x: Text) -> Text reads "Looks"
}
tools audit { url: "http://127.0.0.1:9"  tool put(line: Text) -> Text once "Logs" }
agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

workflow told(what: Text, name: Text, given: Json = {}, output: Json? = none) -> Text {
  call put(line: "{what} {name} {given} {output ?? "-"}") -> a: Text
  return a
}
task sum(a: Text) -> s: Text { goal: "Sum {a}"  ensure s.len > 0 else "x" }
"#;

/// The program with one test, whose tools answer.
fn play(src: &str, test: &str) {
    let src = format!(
        r#"{HEAD}{src}
test "t" {{
  tool add returns Item {{ name: "x", price: 3 }}
  tool look returns "seen"
  tool put returns "ok"
  {test}
}}
"#
    );
    let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{src}\n{}", r.failures.join("\n"));
    }
}

fn refused(src: &str, words: &[&str]) {
    let errs = Program::parse(&format!("{HEAD}{src}"))
        .err()
        .unwrap_or_default();
    let all = errs.join("\n");
    for w in words {
        assert!(all.contains(w), "{src}\n`{w}` is not in:\n{all}");
    }
}

const BOTH: &str = r#"{
    run told(what: "b", name: "{step.kind}:{step.name}", given: step.given)
    proceed
    run told(what: "a", name: "{step.kind}:{step.name}", output: step.output)
  }"#;

/// Each kind of step, with what it is given and what it gave.
#[test]
fn every_kind_of_step() {
    play(
        &format!(
            r#"main() -> Text {{
  agent: clerk
  around step {BOTH}
  call add(item: "x", n: 1) -> got: Item
  run sum(got.name) -> s
  task write -> w: Text {{ goal: "W"  ensure w.len > 0 else "x" }}
  ask owner -> ok: Bool {{ label: "ok?" }}
  wait for signal paid timeout 3d -> p
  emit paid(3)
  say "hello"
  wait 2s
  return got.name
}}"#
        ),
        r#"task sum returns "five"
  task write returns "words"
  answer ok with provide true
  signal paid(7)
  run main() as owner
  expect called put(line: "b call:shop.add {\"item\":\"x\",\"n\":1} -")
  expect called put(line: "a call:shop.add {} {\"name\":\"x\",\"price\":3}")
  expect called put(line: "b task:sum {\"a\":\"x\"} -")
  expect called put(line: "a task:sum {} five")
  expect called put(line: "a task:write {} words")
  expect called put(line: "a ask:ok {} true")
  expect called put(line: "a wait:paid {} 7")
  expect called put(line: "b emit:paid 3 -")
  expect called put(line: "a say:say {} -")
  expect called put(line: "a wait:2s {} -")
  expect called put 16 times"#,
    );
}

/// In a loop, in branches, in a `try`; and around these.
#[test]
fn in_blocks_and_around_them() {
    let steps = r#"
  let got = for k in [1, 2] parallel 2 { call look(x: "{k}") -> p: Text  yield p }
  t = try { call look(x: "1") -> l: Text  yield l } on fail { skip }
  parallel { call look(x: "p") -> p1: Text  call look(x: "q") -> p2: Text }
  return "{got.len} {t ?? ""} {p1}{p2}"
}"#;
    play(
        &format!("main() -> Text {{\n  around call {BOTH}{steps}"),
        "run main() as owner\n  expect result == \"2 seen seenseen\"\n  expect called put 10 times",
    );
    play(
        &format!("main() -> Text {{\n  around for, try, parallel {BOTH}{steps}"),
        r#"run main() as owner
  expect result == "2 seen seenseen"
  expect called put(line: "a for:got {} [\"seen\",\"seen\"]")
  expect called put(line: "a try:t {} seen")
  expect called put 6 times"#,
    );
    // However it is held, a `run` is one step.
    play(
        &format!(
            r#"main() -> Text {{
  around run {BOTH}
  run other("x") -> o {{ within: 20m  on fail {{ retry 2 }} }}
  run other("y") -> p {{ on fail {{ skip }} }}
  return "{{o}}{{p ?? ""}}"
}}
workflow other(x: Text) -> Text {{ call look(x: x) -> y: Text  return y }}"#
        ),
        r#"run main() as owner
  expect called put(line: "b run:other {\"x\":\"y\"} -")
  expect called put(line: "a run:other {} seen")
  expect called put 4 times"#,
    );
}

/// The first written is the outermost, and the names of one are its own.
#[test]
fn several_and_their_names() {
    play(
        r#"main(n: Int = 3) -> Text {
  around call { let k = "own"  say "1 {k}"  proceed  say "4 {k} {step.output}" }
  around call when step.name.starts_with("shop.") {
    if n > 2 { say "2 {step.name}" }
    proceed
    say "3"
  }
  let k = "theirs"
  call look(x: k) -> a: Text
  call put(line: a) -> b: Text
  return b
}"#,
        r#"run main() as owner
  expect said "1 own"
  expect said "2 shop.look"
  expect said "4 own seen"
  expect !said "2 audit.put""#,
    );
}

/// What stands before a step may keep it from being played.
#[test]
fn a_step_that_is_not_let_through() {
    play(
        r#"main(n: Int = 3) -> Text {
  around call { if step.name == "shop.add" && n > 2 { fail "not today" }  proceed }
  call add(item: "x", n: 1) -> g: Item
  return g.name
}"#,
        r#"run main() as owner
  expect failed "not today"
  expect called add 0 times"#,
    );
}

/// At the top of a program: every workflow, but those it runs itself.
#[test]
fn of_the_whole_program() {
    play(
        r#"around call { run told(what: "b", name: step.name)  proceed }
main() -> Text {
  call look(x: "k")
  run other() -> o
  return o
}
workflow other() -> Text { call look(x: "z") -> y: Text  return y }"#,
        "run main() as owner\n  expect called put 2 times",
    );
}

/// In a file of a folder too, whose names it reads as the rest of it does.
#[test]
fn in_a_module() {
    let dir = std::env::temp_dir().join(format!("leash-around-mod-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "main.leash",
        r#"use roles { owner }
tools shop { url: "http://127.0.0.1:9"  tool look(x: Text) -> Text reads "Looks" }
around call { run lib::log::kept(step.name)  proceed }
main() -> Text {
  call look(x: "k") -> y: Text
  run lib::log::other("z") -> z
  return "{y}{z}"
}
test "t" {
  tool look returns "seen"
  run main() as owner
  expect said "kept shop.look"
  expect said "inner shop.look"
  expect result == "seenseen"
}
"#,
    );
    write(
        "lib/log.leash",
        r#"public workflow kept(line: Text) -> Text { say "kept {line}"  return line }
public workflow other(x: Text) -> Text {
  around call { run mine(step.name)  proceed }
  call look(x: x) -> y: Text
  return y
}
private workflow mine(line: Text) -> Text { say "inner {line}"  return line }
"#,
    );
    let p = Program::load(&dir.to_string_lossy()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    for r in p.test() {
        assert!(r.failures.is_empty(), "{}", r.failures.join("\n"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What it adds is steps like any others: the numbers of those written do
/// not move, and a text from outside keeps its mark.
#[test]
fn it_writes_steps() {
    let with = |around: &str| {
        let src = format!(
            "{HEAD}main() -> Text {{ {around} call look(x: \"k\") -> y: Text  say y  return y }}"
        );
        let p = Program::parse(&src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let main = p.file.workflow("main").expect("it is there");
        let steps = main.body.steps.iter();
        steps.map(|s| (s.label(), s.num())).collect::<Vec<_>>()
    };
    let label = "call look -> y".to_string();
    assert_eq!(with("")[0], (label.clone(), Some(1)));
    let woven = with("around call { say \"a\"  proceed  say \"b\" }");
    assert_eq!(woven[0], ("say".to_string(), Some(3)));
    assert_eq!(woven[1], (label, Some(1)));
    assert_eq!(woven[2], ("say".to_string(), Some(4)));
    refused(
        r#"main(q: Text untrusted) -> Text {
  around call { proceed  run told(what: "a", name: step.name, given: step.given) }
  call look(x: q) -> y: Text
  return "x"
}"#,
        &["`call put` acts, and its input `line` is untrusted text: the input `q` of `main`"],
    );
}

/// A run that waits in one goes on in it.
#[test]
fn a_run_that_waits_in_one() {
    let p = Program::parse(
        r#"
use roles { owner }
signal paid: Int
workflow sure(what: Text) -> Bool {
  ask owner -> ok: Bool { label: "May it go on?"  show: what }
  return ok
}
main(n: Int = 2) -> Text {
  around emit {
    run sure(what: "{step.name} {step.given}") -> ok
    if !ok { fail "refused: {step.name}" }
    proceed
  }
  emit paid(n)
  return "done"
}"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let dir = std::env::temp_dir().join(format!("leash-around-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let journal = dir.join("r.jsonl").to_string_lossy().into_owned();
    let _ = std::fs::remove_file(&journal);
    let run = || {
        let e = Engine::live(&p).journal(&journal);
        e.run(None, &json!({}), &json!({}), "owner")
    };
    let read = || std::fs::read_to_string(&journal).unwrap();
    run().unwrap();
    assert!(
        read().contains("ask.waiting") && !read().contains("signal.sent"),
        "{}",
        read()
    );
    let answered = std::process::Command::new(env!("CARGO_BIN_EXE_leash"))
        .args([
            "answer", &journal, "1.2.1", "provide", "--value", "true", "--as", "owner",
        ])
        .output()
        .unwrap();
    assert!(answered.status.success(), "{answered:?}");
    run().unwrap();
    assert!(read().contains("\"run.done\""), "{}", read());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_is_refused() {
    let of = |around: &str| {
        format!("main(n: Int = 1) -> Text {{\n  {around}\n  call look(x: \"k\") -> y: Text\n  return y\n}}")
    };
    for (around, words) in [
        (
            "around ask { say \"x\"  proceed }",
            "stands around nothing: no step of `main` is an `ask`",
        ),
        (
            "around call when step.name == \"shop.loko\" { say \"x\"  proceed }",
            "no step of `main` is a `call` for which `step.name == \"shop.loko\"` holds",
        ),
        (
            "around call when n > 1 { say \"x\"  proceed }",
            "it reads `step.kind` and `step.name`, and not `n`",
        ),
        (
            "around call { say \"{step.output}\"  proceed }",
            "read it after `proceed`",
        ),
        (
            "around call { say \"{step.nam}\"  proceed }",
            "`step.nam`: of the step it stands around it reads",
        ),
        (
            "around call { say \"{y}\"  proceed }",
            "reads `y`, which a step of `main` makes",
        ),
        (
            "around call { say \"x\" }",
            "says where the step itself is played, with `proceed`",
        ),
        (
            "around call { proceed  say \"x\"  proceed }",
            "`proceed` stands once in an `around`",
        ),
        (
            "around call { proceed }",
            "nothing stands before `proceed`, nor after it",
        ),
        (
            "around cal { say \"x\"  proceed }",
            "no kind of step is called so (did you mean `call`?)",
        ),
        (
            "around call { ask owner -> ok: Bool { label: \"x\" }  proceed }",
            "write it in a workflow of its own, and `run` that",
        ),
        (
            "before call { log started }",
            "stand in an `around`: `around call {",
        ),
        (
            "before task { run told(\"b\", \"x\") }",
            "once, in an `around`",
        ),
        ("proceed", "`proceed` is the step itself, in an `around`"),
    ] {
        refused(&of(around), &[words]);
    }
    refused(
        "around call { say \"{n}\"  proceed }\nmain(n: Int = 1) -> Text { call look(x: \"k\") -> y: Text  return y }",
        &["stands around the steps of every workflow, and reads `n`"],
    );
}
