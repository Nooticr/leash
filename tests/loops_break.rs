//! `break` and `continue`: a loop left early. The steps not played are not
//! owed, what was yielded stays, the journal says where the loop was left,
//! and a run read back (an audit, a run resumed after a person answered)
//! comes to the same.

use leash::Program;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn accepted(src: &str) -> Program {
    Program::parse(src).unwrap_or_else(|e| panic!("refused:\n{}\n{src}", e.join("\n")))
}

fn refused(src: &str, why: &str) {
    match Program::parse(src) {
        Ok(_) => panic!("accepted, but should be refused for: {why}\n{src}"),
        Err(errs) => assert!(
            errs.iter().any(|e| e.contains(why)),
            "refused, but not for `{why}`:\n{}",
            errs.join("\n")
        ),
    }
}

fn plays(src: &str) {
    let p = accepted(src);
    let reports = p.test();
    assert!(!reports.is_empty(), "no test block in:\n{src}");
    for r in reports {
        assert!(
            r.failures.is_empty(),
            "test \"{}\":\n{}",
            r.name,
            r.failures.join("\n")
        );
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("leash-loops-break-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `leash ARGS` in `dir`: the exit code, and stdout and stderr together.
fn leash_in(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_leash"))
        .args(args)
        .current_dir(dir)
        .env_remove("LEASH_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn events(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const HEAD: &str = r#"
agent a { provider: http url: "http://agent.invalid" }
use roles { owner }
"#;

// ------------------------------------------------------------- continue

#[test]
fn continue_skips_the_rest_of_an_item_and_keeps_what_it_yielded() {
    plays(&format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  let tickets = ["t1", "t2", "t3"]
  let out = for t in tickets {{
    yield "seen {{t}}"
    if t == "t2" {{ continue }}
    task reply -> text: Text {{ goal: "Answer {{t}}" ensure text.len > 0 }}
    yield "{{t}}: {{text}}"
  }}
  return out.join("; ")
}}
test "the second ticket is passed over" {{
  run main() as owner
  task reply returns "ok"
  expect done
  expect result == "seen t1; t1: ok; seen t2; seen t3; t3: ok"
  expect event item.skipped in main
}}
"#
    ));
}

#[test]
fn continue_inside_a_match_arm_leaves_the_item() {
    plays(
        r#"
main -> Text {
  let out = for n in [1, 2, 3, 4] {
    match n % 2 {
      0 => { continue }
      _ => { say "odd" }
    }
    yield n * 10
  }
  return "{out}"
}
test "only the odd ones get past the match" {
  run main()
  expect result == "[10,30]"
}
"#,
    );
}

// ---------------------------------------------------------------- break

#[test]
fn break_stops_later_items_and_the_loop_gives_what_was_yielded() {
    plays(&format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  let out = for t in ["t1", "t2", "t3", "t4"] {{
    task reply -> text: Text {{ goal: "Answer {{t}}" ensure text.len > 0 }}
    yield "{{t}}: {{text}}"
    if text == "stop" {{ break }}
    yield "{{t}} done"
  }}
  return out.join("; ")
}}
test "the second answer stops the loop" {{
  run main() as owner
  task reply when t == "t2" returns "stop"
  task reply returns "ok"
  expect done
  expect result == "t1: ok; t1 done; t2: stop"
  expect event loop.broke in main
}}
test "no stop: every item" {{
  run main() as owner
  task reply returns "ok"
  expect result == "t1: ok; t1 done; t2: ok; t2 done; t3: ok; t3 done; t4: ok; t4 done"
}}
"#
    ));
}

#[test]
fn break_leaves_the_innermost_loop_only() {
    plays(
        r#"
main -> Text {
  let rows = for i in [1, 2, 3] {
    let cells = for j in [1, 2, 3] {
      if j > i { break }
      yield i * 10 + j
    }
    yield cells.len
  }
  return "{rows}"
}
test "each row stops at its own length" {
  run main()
  expect result == "[1,2,3]"
}
"#,
    );
}

#[test]
fn break_is_allowed_in_an_isolated_loop() {
    plays(&format!(
        r#"{HEAD}
workflow main() -> Text {{
  agent: a
  access {{ run: [owner] decide: [owner] }}
  let done = for t in ["t1", "t2", "t3", "t4"] isolated as lost {{
    task reply -> text: Text {{
      goal: "Answer {{t}}"
      ensure text != "boom"
      on fail {{ notify owner "lost" abort }}
    }}
    if text == "enough" {{ break }}
    yield t
  }}
  return done.join(",") + " | {{lost.len}} set aside"
}}
test "one is set aside, then the loop is left" {{
  run main() as owner
  task reply when t == "t1" returns "boom"
  task reply when t == "t3" returns "enough"
  task reply returns "ok"
  expect done
  expect result == "t2 | 1 set aside"
}}
"#
    ));
}

#[test]
fn a_repeat_is_left_by_break_and_a_round_passed_over_by_continue() {
    plays(
        r#"
main -> Text {
  let last = repeat up to 5 until round > 10 {
    if round == 2 { continue }
    yield round
    if round == 3 { break }
  }
  return "{last}"
}
test "the third round breaks: the loop ends, met or not" {
  run main()
  expect done
  expect result == "3"
  expect event item.skipped in main
  expect event loop.broke in main
}
"#,
    );
}

// ------------------------------------------------------------- refusals

#[test]
fn break_and_continue_outside_a_loop_are_refused() {
    refused(
        "main -> Text {\n  break\n  return \"x\"\n}\n",
        "`break` stands outside any loop",
    );
    refused(
        "main -> Text {\n  if true { continue }\n  return \"x\"\n}\n",
        "`continue` stands outside any loop",
    );
    // A workflow written inside a loop is a world of its own.
    refused(
        r#"
main -> Text {
  for x in [1] {
    workflow inner() -> Text {
      if true { break }
      return "x"
    }
  }
  return "x"
}
"#,
        "`break` stands outside any loop",
    );
}

#[test]
fn break_and_continue_where_items_run_side_by_side_are_refused() {
    refused(
        r#"
main -> Text {
  for x in [1, 2] parallel 2 {
    if x == 1 { continue }
    say "x"
  }
  return "x"
}
"#,
        "`continue` inside a `for ... parallel`",
    );
    refused(
        r#"
main -> Text {
  for y in [1] {
    start w() -> job
    if y == 1 { break }
    await job -> out
  }
  return "x"
}
workflow w() -> Text { return "x" }
"#,
        "`break` inside a `parallel` block",
    );
    // A sequential loop inside a parallel one is its own: it may be left.
    accepted(
        r#"
main -> Text {
  for x in [1, 2] parallel 2 {
    for y in [1, 2] {
      if y == 2 { break }
      say "y"
    }
  }
  return "x"
}
"#,
    );
}

#[test]
fn steps_after_break_in_the_same_block_are_refused() {
    refused(
        "main -> Text {\n  for x in [1] {\n    continue\n    say \"never\"\n  }\n  return \"x\"\n}\n",
        "the steps after it in this block would never be played",
    );
}

#[test]
fn break_and_continue_are_words_of_the_language() {
    refused(
        "main -> Text {\n  let break = 1\n  return \"x\"\n}\n",
        "`break` is a reserved word",
    );
    refused(
        "main -> Text {\n  let continue = 1\n  return \"x\"\n}\n",
        "`continue` is a reserved word",
    );
}

// ------------------------------------------- journal, audit, resumed runs

/// Each item asks the owner, except the ones `continue` passes over; the
/// fourth item breaks. A `run` step after the ask is owed per item played.
const ASKS: &str = r#"
use roles { owner }
main -> Text {
  let got = for x in [1, 2, 3, 4, 5] {
    yield x
    if x == 1 { continue }
    if x == 4 { break }
    ask owner -> ok: Approval { label: "Go on?" show: x }
    run note(x) -> n
    yield n
  }
  return "{got}"
}
workflow note(x: Int) -> Int {
  return x * 10
}
"#;

#[test]
fn a_run_that_waits_after_a_continue_resumes_to_the_same_result_and_audits_clean() {
    let d = scratch("resume");
    std::fs::write(d.join("main.leash"), ASKS).unwrap();
    let run = |d: &Path| {
        leash_in(
            d,
            &[
                "run",
                ".",
                "--journal",
                "r.jsonl",
                "--view",
                "lines",
                "--as",
                "owner",
            ],
        )
    };
    let (code, said) = run(&d);
    assert_eq!(code, 2, "waits for the owner on the second item: {said}");
    assert!(said.contains("item.skipped"), "{said}");
    // Waiting: nothing is wrong, the rest is not reached yet.
    let (code, said) = leash_in(&d, &["audit", ".", "r.jsonl"]);
    assert_eq!(code, 2, "{said}");
    for ask in ["1.1[1]", "1.1[2]"] {
        let (code, said) = leash_in(&d, &["answer", "r.jsonl", ask, "approve", "--as", "owner"]);
        assert_eq!(code, 0, "{said}");
        let (_, said) = run(&d);
        assert!(said.contains("resuming"), "{said}");
    }
    let (code, said) = run(&d);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("\"[1,2,20,3,30,4]\""), "{said}");
    let evs = events(&d.join("r.jsonl"));
    let of = |k: &str| {
        evs.iter()
            .filter(|e| e["kind"] == k)
            .cloned()
            .collect::<Vec<_>>()
    };
    // Once each, however many times the run was played again.
    let skipped = of("item.skipped");
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["data"]["item"], 0);
    let broke = of("loop.broke");
    assert_eq!(broke.len(), 1, "{broke:?}");
    assert_eq!(broke[0]["data"]["item"], 3);
    assert_eq!(broke[0]["data"]["of"], 5);
    // Nothing after the break was begun.
    assert!(
        !evs.iter()
            .any(|e| e["addr"].as_str().unwrap_or("").contains("[4]")),
        "{evs:?}"
    );
    // The audit owes neither the steps after `continue` nor the items after
    // `break`: the run played its whole plan.
    let (code, said) = leash_in(&d, &["audit", ".", "r.jsonl"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("5 of 5 planned step(s) played"), "{said}");
    assert!(!said.contains("not played"), "{said}");
    // Played again over the finished journal: the same result, nothing new.
    let before = evs.len();
    let (code, said) = run(&d);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("\"[1,2,20,3,30,4]\""), "{said}");
    assert_eq!(events(&d.join("r.jsonl")).len(), before);
}

#[test]
fn the_plan_shows_where_a_loop_may_be_left() {
    let d = scratch("plan");
    std::fs::write(d.join("main.leash"), ASKS).unwrap();
    let (code, said) = leash_in(&d, &["plan", "."]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("continue"), "{said}");
    assert!(said.contains("break"), "{said}");
}
